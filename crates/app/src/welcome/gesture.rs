//! Owned `WebView` gesture animation and its single native resume action.

use std::sync::atomic::{AtomicU64, Ordering};

use dioxus::prelude::*;

static NEXT_OWNER: AtomicU64 = AtomicU64::new(1);

/// Keep the pointer controller and animation tied to this welcome instance.
#[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument)]
pub(super) fn use_owner() -> u64 {
    let owner = use_hook(|| NEXT_OWNER.fetch_add(1, Ordering::Relaxed));
    use_drop(move || {
        document::eval(&format!(
            "window.dispatchEvent(new CustomEvent('kavi:welcome-detach',{{detail:{owner}}}));"
        ));
    });
    owner
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ResumeIntent {
    resume: bool,
    epoch: u64,
}

/// Attach after mounting; movement stays in the `WebView`, only activation crosses to Rust.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip(on_resume))
)]
pub(super) fn mount(owner: u64, on_resume: EventHandler<()>) {
    spawn(async move {
        let playback = include_str!("video/playback.js");
        #[cfg(feature = "perf_metrics")]
        let playback = super::video::observed_playback(playback);
        let mut eval = document::eval(&format!(
            "const welcomeOwner = {owner};\n{}\n{}",
            include_str!("gesture/pull.js"),
            playback
        ));
        while let Ok(intent) = eval.recv::<ResumeIntent>().await {
            if !intent.resume {
                break;
            }
            if crate::app::modal::allows_input(intent.epoch) {
                #[cfg(all(debug_assertions, feature = "trace_logs"))]
                tracing::trace!(owner, "Welcome elastic pull committed");
                on_resume.call(());
            }
        }
    });
}
