//! Presentation readiness for fixed-layout rendering (`WebView.postVisualStateCallback`).
//!
//! The zoom controller inserts a sharp canvas tile asynchronously; on Android the
//! synchronous compositor may have gone idle after the gesture and never draw it.
//! `postVisualStateCallback` schedules a frame for the current DOM state and reports
//! when it is ready to draw. This module owns the JS request side
//! (`window.__kaviPdfVisualState`) and the native handler: one eval channel per
//! fixed document carries `token` requests to Rust; Android forwards them through
//! Wry's JNI handle to `VisualState.request`, whose callback evaluates
//! `settle(token)`. Elsewhere the request settles immediately (no adapter needed).
//!
//! A reply means "a frame containing the requested DOM is ready", not physical
//! presentation; it is only observed under the render token that requested it.

use dioxus::prelude::*;

use crate::book_loader::LoadedBook;

/// JavaScript request/settle surface used by the zoom controller.
///
/// `request(token, page)` records the latest pending token and forwards it to the
/// native channel; `settle(token)` resolves it. A newer request supersedes an older
/// pending one, so a late native reply for a superseded token is ignored.
pub const VISUAL_STATE_JS: &str = r"
(function(){
  var vs = window.__kaviPdfVisualState = window.__kaviPdfVisualState || {};
  vs.pending = 0;
  vs.settled = 0;
  vs.request = function(token, page) {
    vs.pending = token;
    if (vs.send) {
      vs.send(JSON.stringify({ token: token, page: page }));
    } else {
      vs.settle(token);
    }
  };
  vs.settle = function(token) {
    if (token !== vs.pending) {
      return;
    }
    vs.pending = 0;
    vs.settled = token;
    window.dispatchEvent(new CustomEvent('kavi:pdf-visual-state', { detail: { token: token } }));
  };
})();
";

/// Channel script: binds `vs.send` to this eval and ends on the next registration.
const CHANNEL_JS: &str = r"
if (window.__kaviPdfVisualStop) { window.__kaviPdfVisualStop(); }
var vs = window.__kaviPdfVisualState;
vs.send = function(message) { dioxus.send(message); };
window.__kaviPdfVisualStop = function() {
  vs.send = null;
  window.__kaviPdfVisualStop = null;
  dioxus.send('');
};
";

/// One request forwarded by the JS side.
#[derive(serde::Deserialize)]
struct Request {
    token: u64,
    #[serde(default)]
    page: u32,
}

ebook_engine::traceable_const! {
/// Debug-only trace of a forwarded request; compiled out of release and feature-off builds.
#[allow(unused_variables, reason = "release builds compile the trace away")]
fn trace_request(token: u64, page: u32, forwarded: bool) {
    #[cfg(all(debug_assertions, feature = "trace_logs"))]
    tracing::trace!(token, page, forwarded, "pdf visual state request");
}
}

/// Register the native visual-state handler for the currently open fixed document.
///
/// The channel restarts with the loaded book and stops when the book is no longer a
/// fixed document; a request that arrives after that is dropped by the JS `stop`.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn use_visual_state(loaded: Signal<LoadedBook>) -> Resource<()> {
    use_resource(move || async move {
        let book = loaded();
        if !book.is_fixed() {
            return;
        }
        drop(book);
        document::eval(VISUAL_STATE_JS);
        let mut eval = document::eval(CHANNEL_JS);
        while let Ok(message) = eval.recv::<String>().await {
            if message.is_empty() {
                break;
            }
            let Ok(request) = serde_json::from_str::<Request>(&message) else {
                continue;
            };
            let forwarded = forward(request.token);
            trace_request(request.token, request.page, forwarded);
            if !forwarded {
                // No native adapter on this platform: the DOM insertion is the
                // presentation event, so the request settles at once.
                document::eval(&format!(
                    "window.__kaviPdfVisualState && window.__kaviPdfVisualState.settle({});",
                    request.token
                ));
            }
        }
    })
}

/// Forward the request to `VisualState.request` on the Wry WebView thread.
///
/// Returns `false` when the request could not be handed to the platform (the
/// WebView object is not available yet); the caller then settles it directly.
#[cfg(target_os = "android")]
fn forward(token: u64) -> bool {
    use dioxus::mobile::wry::JniHandle;

    JniHandle.exec(move |env, activity, webview| {
        if webview.is_null() {
            settle_from_native(token);
            return;
        }
        if let Err(error) = call_request(env, activity, webview, token) {
            #[cfg(all(debug_assertions, feature = "trace_logs"))]
            tracing::warn!(token, %error, "VisualState.request did not apply");
            let _ = &error;
            settle_from_native(token);
        }
    });
    true
}

/// Settle a request from the native side when the platform call is unavailable.
#[cfg(target_os = "android")]
fn settle_from_native(token: u64) {
    document::eval(&format!(
        "window.__kaviPdfVisualState && window.__kaviPdfVisualState.settle({token});"
    ));
}

/// JNI call `VisualState.request(activity, webView, token)` through the application
/// class loader (the Wry pipe thread is native, so `FindClass` would not see app classes).
#[cfg(target_os = "android")]
fn call_request(
    env: &mut jni::JNIEnv,
    activity: &jni::objects::JObject,
    webview: &jni::objects::JObject,
    token: u64,
) -> Result<(), jni::errors::Error> {
    use jni::objects::{JClass, JValue};

    let loader = env
        .call_method(activity, "getClassLoader", "()Ljava/lang/ClassLoader;", &[])?
        .l()?;
    let name = env.new_string("app.kavi.reader.VisualState")?;
    let class: JClass = env
        .call_method(
            &loader,
            "loadClass",
            "(Ljava/lang/String;)Ljava/lang/Class;",
            &[JValue::Object(&name)],
        )?
        .l()?
        .into();
    // `postVisualStateCallback` takes a Java `long`; the token is a JS-side counter
    // that never reaches the sign bit.
    let request_id = i64::try_from(token).unwrap_or(i64::MAX);
    env.call_static_method(
        &class,
        "request",
        "(Landroid/app/Activity;Landroid/webkit/WebView;J)V",
        &[
            JValue::Object(activity),
            JValue::Object(webview),
            JValue::Long(request_id),
        ],
    )?;
    Ok(())
}

/// Non-Android platforms have no compositor adapter; the DOM insertion is the event.
#[cfg(not(target_os = "android"))]
const fn forward(_token: u64) -> bool {
    false
}
