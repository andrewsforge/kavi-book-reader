//! Shared sheet chrome; source-specific controls never share sort state.

use super::{position, remote_kind, shelf, LibTab};
use crate::{i18n::tr, library::ScanProgress};
use dioxus::prelude::*;

/// The physical and API browsers share dismissal, status, source cards and layout.
#[component]
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) fn Frame(
    controls: Element,
    #[props(default)] calibre: bool,
    #[props(default = rsx! {})] search: Element,
    children: Element,
    libs: Vec<LibTab>,
    active: Option<u32>,
    view_key: String,
    scanning: bool,
    refresh_blocked: bool,
    error: Option<String>,
    progress: Option<ScanProgress>,
    on_switch: EventHandler<u32>,
    on_close: EventHandler<()>,
    on_refresh: EventHandler<()>,
) -> Element {
    let owner = position::use_owner();
    use_drop(move || shelf::hold::detach(owner));
    rsx! {
        div { class: "library-shade",
            onpointerdown: move |event| event.stop_propagation(),
            onpointerup: move |event| event.stop_propagation(),
            onclick: move |event| { event.stop_propagation(); on_close.call(()); }
        }
        div { class: if calibre { "library calibre-library" } else { "library" }, "data-library-position": view_key,
            "data-library-owner": owner, "data-library-scanning": scanning,
            onmounted: move |_| { position::mount(owner); shelf::hold::mount(owner); },
            crate::overlay_dismiss::Handle { panel: crate::overlay_dismiss::Panel::Library, on_close }
            div { class: "lib-bar",
                div { class: "lib-bar-actions",
                    strong { style: "flex:1", {tr("lib.title")} }
                    if !calibre { {controls.clone()} }
                    button { disabled: scanning || refresh_blocked, onclick: move |_| on_refresh.call(()), {tr("lib.refresh")} }
                    button { onclick: move |_| on_close.call(()), {tr("lib.close")} }
                }
                if progress.is_some() || scanning || error.is_some() {
                    div { class: "lib-status-row",
                        if let Some(value) = progress {
                            { let (label, done, total) = match value {
                                ScanProgress::Walk(n) => (tr("lib.scan.walk"), n, 0),
                                ScanProgress::Meta(d, t) => (tr("lib.scan.meta"), d, t),
                                ScanProgress::Covers(d, t) => (tr("lib.scan.covers"), d, t),
                            };
                            rsx! { div { class: "lib-sync",
                                span { class: "lib-sync-phase", "{label}" }
                                span { class: "lib-sync-num", if total > 0 { "{done} / {total}" } else { "{done}" } }
                                if total > 0 { div { class: "lib-sync-bar",
                                    div { class: "lib-sync-fill", style: format!("width: {}%;", (done * 100).checked_div(total).unwrap_or(0)) }
                                } }
                            } } }
                        }
                        if scanning { div { class: "spinner-sm" } }
                        if let Some(error) = error { span { class: "lib-offline", title: "{error}", {tr("lib.offline")} } }
                    }
                }
            }
            div { class: if calibre { "library-content calibre-browser" } else { "library-content" },
            if calibre { div { class: "calibre-controls", role: "group", "aria-label": tr("calibre.browse.label"), {controls} } }
            {search}
            if libs.len() >= 2 { div { class: "lib-switch",
                for lib in libs.iter().cloned() {
                    { let class = match (Some(lib.id) == active, lib.available) {
                        (true, _) => "lib-sq on", (false, true) => "lib-sq", (false, false) => "lib-sq unavailable",
                    };
                    rsx! { button { key: "{lib.id}", class, title: "{lib.uri}",
                        onclick: move |_| { if lib.available { on_switch.call(lib.id); } },
                        svg { class: "lib-sq-icon", view_box: "0 0 24 24", width: "26", height: "26",
                            g { fill: "currentColor",
                                rect { x: "3", y: "4", width: "3.4", height: "16", rx: ".7" }
                                rect { x: "8", y: "4", width: "3.4", height: "16", rx: ".7" }
                                rect { x: "13.2", y: "4.4", width: "3.4", height: "16", rx: ".7", transform: "rotate(12 14.9 12.4)" }
                                rect { x: "2", y: "20.4", width: "20", height: "1.8", rx: ".9" }
                            }
                        }
                        span { class: if crate::library::backend::calibre::is_locator(&lib.uri) { "lib-sq-name calibre-host" } else { "lib-sq-name" }, "{lib.name}" }
                        if let Some(kind) = remote_kind(&lib.uri) { span { class: "lib-sq-uri", "{kind}" } }
                    } } }
                }
            } }
            {children}
            }
        }
    }
}
