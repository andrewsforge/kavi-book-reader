#![cfg(all(debug_assertions, feature = "trace_logs"))]

//! Debug-only viewport diagnostics for P-014.
//!
//! This one-shot probe reads webview viewport metrics, round-trips them to Rust
//! through `document::eval`, and trace-logs the compact JSON payload. It is never
//! compiled in release builds and exists only to verify the CSS-pixel to device
//! mapping without assuming an implicit webview zoom.

use dioxus::prelude::*;

/// Build the JavaScript viewport probe evaluated inside the webview.
#[must_use]
pub fn probe_js() -> String {
    r"
(function(){
  function send(m){ try { dioxus.send(m); } catch(e){} }
  try {
    var vv = window.visualViewport || null;
    send(JSON.stringify({
      innerWidth: window.innerWidth,
      innerHeight: window.innerHeight,
      clientWidth: document.documentElement ? document.documentElement.clientWidth : null,
      devicePixelRatio: window.devicePixelRatio,
      visualScale: vv ? vv.scale : null,
      visualWidth: vv ? vv.width : null
    }));
  } catch (e) {
    send(JSON.stringify({ error: String((e && e.message) || e || 'unknown') }));
  }
})();
"
    .to_owned()
}

/// Run the one-shot viewport probe and log its JSON reply.
// `dioxus` `Eval` is `!Send` by design; this future runs on the dioxus local
// (single-threaded) executor via `spawn`, which never moves it across threads —
// the same pattern as the inline `eval.recv().await` calls in `main.rs`.
#[allow(
    clippy::future_not_send,
    reason = "dioxus Eval is !Send; runs on the local executor"
)]
pub async fn run() {
    let mut eval = document::eval(&probe_js());
    if let Ok(msg) = eval.recv::<String>().await {
        // Default target = module path `kavi_reader_app::viewport_probe`, which
        // matches the `kavi_reader_app=trace` env-filter; a custom target would be
        // dropped by the default filter. "viewport_probe" stays in the text to grep.
        tracing::info!("viewport_probe: {msg}");
    }
}
