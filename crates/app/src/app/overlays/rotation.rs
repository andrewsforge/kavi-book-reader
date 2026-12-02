//! Android whole-interface rotation action in the existing reader toolbar.

use dioxus::prelude::*;

/// Render the native rotation action only where its `WebView` bridge is installed.
#[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument)]
pub(super) fn button() -> Element {
    if !cfg!(target_os = "android") {
        return rsx! {};
    }
    rsx! {
        button {
            id: "kavi-rotate-ui",
            title: crate::i18n::tr("menu.rotate"),
            "aria-label": crate::i18n::tr("menu.rotate"),
            onclick: move |_| { document::eval("window.KaviUiRotation && window.KaviUiRotation.rotate()"); },
            svg { class: "menu-ico-svg menu-rotate-svg", view_box: "0 0 34 34", width: "34", height: "34", "aria-hidden": "true",
                g { fill: "none", stroke: "currentColor", stroke_width: "1.3", stroke_linecap: "round", stroke_linejoin: "round",
                    // The arc shares the button's center, not an offset bend.
                    path { d: "M17 5a12 12 0 0 1 12 12" }
                    path { d: "m26 14 3 3 3-3" }
                }
            }
        }
    }
}
