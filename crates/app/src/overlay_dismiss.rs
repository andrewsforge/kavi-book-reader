//! One mount-owned downward dismissal gesture for Settings and Library.

use dioxus::prelude::*;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_OWNER: AtomicU64 = AtomicU64::new(1);

/// The two existing surfaces that share the drag affordance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Panel {
    /// Settings with its original close callback and native inner scrolling.
    Settings,
    /// Library with its independent App-owned scan and position state.
    Library,
}

impl Panel {
    const fn token(self) -> &'static str {
        match self {
            Self::Settings => "settings",
            Self::Library => "library",
        }
    }
}

/// A decorative line with a full-width touch zone; buttons remain the keyboard
/// dismissal path. The controller and query belong to this mounted component.
#[component]
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(crate) fn Handle(panel: Panel, on_close: EventHandler<()>) -> Element {
    let owner = use_hook(|| NEXT_OWNER.fetch_add(1, Ordering::Relaxed));
    use_drop(move || {
        document::eval(&format!(
            "window.dispatchEvent(new CustomEvent('kavi:overlay-detach',{{detail:{owner}}}));"
        ));
    });
    rsx! {
        div { class: "overlay-grip", "data-overlay-owner": owner,
            "data-overlay-kind": panel.token(),
            onmounted: move |_| mount(owner, panel, on_close),
            span { class: "sheet-grabber", "aria-hidden": "true" }
        }
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct CloseIntent {
    close: bool,
    epoch: u64,
}

/// Keep pointer movement local to the browser; validate the terminal input epoch.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
fn mount(owner: u64, panel: Panel, on_close: EventHandler<()>) {
    // Dioxus owns and cancels this task with the Handle component scope.
    spawn(async move {
        let script = include_str!("overlay_dismiss/gesture.js");
        #[cfg(feature = "perf_metrics")]
        let script = observed_script(script);
        let mut eval = document::eval(&format!(
            "const overlayOwner={owner},overlayKind='{}';\n{script}",
            panel.token()
        ));
        while let Ok(intent) = eval.recv::<CloseIntent>().await {
            if !intent.close {
                break;
            }
            let accepted = crate::app::modal::allows_input(intent.epoch);
            if eval.send(accepted).is_err() {
                #[cfg(all(debug_assertions, feature = "trace_logs"))]
                tracing::debug!("Overlay dismissal acknowledgement channel closed");
                break;
            }
            if accepted {
                on_close.call(());
            }
        }
    });
}

#[cfg(feature = "perf_metrics")]
fn observed_script(script: &str) -> String {
    let mut script = script.to_owned();
    for (marker, phase) in [
        ("cancelled", "'cancelled'"),
        ("committed", "'committed'"),
        ("cancel", "reason"),
        ("released", "current.locked ? 'short' : 'tap'"),
    ] {
        script = script.replace(
            &format!("/* observe:{marker} */"),
            &format!("window.dispatchEvent(new CustomEvent('kavi:performance',{{detail:{{kind:'overlay_dismiss',source:overlayKind,phase:({phase}),distance:travel,duration_us:0}}}}));"),
        );
    }
    script
}
