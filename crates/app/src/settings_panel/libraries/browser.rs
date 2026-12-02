//! SMB share/folder navigation, separate from connection configuration.

use crate::i18n::tr;
use dioxus::prelude::*;

/// Render the existing SMB folder browser with a parent-owned loading callback.
#[component]
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) fn Browser(
    br_open: Signal<bool>,
    br_share: Signal<Option<String>>,
    br_path: Signal<String>,
    br_items: Signal<Vec<String>>,
    br_busy: Signal<bool>,
    br_err: Signal<Option<String>>,
    smb_share: Signal<String>,
    smb_path: Signal<String>,
    on_load: EventHandler<(Option<String>, String)>,
) -> Element {
    let mut br_open = br_open;
    let mut smb_share = smb_share;
    let mut smb_path = smb_path;
    rsx! {
        // Share browser (T-006): share list → folders of the level.
        if br_open() {
            div { class: "picker-shade", onclick: move |_| br_open.set(false) }
            div { class: "lib-form browse",
                div { class: "lib-form-title",
                    {br_share().map_or_else(|| tr("libset.shares"), |s| {
                        let p = br_path();
                        if p.is_empty() { format!("/{s}") } else { format!("/{s}/{p}") }
                    })}
                }
                if br_busy() {
                    div { class: "set-row", span { class: "set-hint", {tr("common.loading")} } }
                } else if let Some(e) = br_err() {
                    div { class: "set-row", span { class: "lib-test-err", "{e}" } }
                } else {
                    div { class: "lib-browse",
                        if br_share().is_some() {
                            button {
                                class: "lib-browse-item up",
                                onclick: move |_| {
                                    let cur = br_path();
                                    if cur.is_empty() {
                                        on_load.call((None, String::new())); // back to the share list
                                    } else {
                                        let parent = cur.rsplit_once('/').map(|(d, _)| d.to_owned()).unwrap_or_default();
                                        on_load.call((br_share(), parent));
                                    }
                                },
                                "↑ ", {tr("lib.up")}
                            }
                        }
                        for item in br_items() {
                            {
                                let label = item.clone();
                                rsx! {
                                    button {
                                        key: "{label}",
                                        class: "lib-browse-item",
                                        onclick: move |_| {
                                            match br_share() {
                                                None => on_load.call((Some(item.clone()), String::new())),
                                                Some(sh) => {
                                                    let cur = br_path();
                                                    let next = if cur.is_empty() { item.clone() } else { format!("{cur}/{item}") };
                                                    on_load.call((Some(sh), next));
                                                }
                                            }
                                        },
                                        "📁 {label}"
                                    }
                                }
                            }
                        }
                        if br_items().is_empty() {
                            div { class: "set-row", span { class: "set-hint", {tr("common.empty")} } }
                        }
                    }
                }
                div { class: "lib-form-actions",
                    button { class: "set-btn muted", onclick: move |_| br_open.set(false), {tr("common.cancel")} }
                    if let Some(sh) = br_share() {
                        button {
                            class: "set-btn",
                            onclick: move |_| {
                                smb_share.set(sh.clone());
                                smb_path.set(br_path());
                                br_open.set(false);
                            },
                            {tr("libset.pick_folder")}
                        }
                    }
                }
            }
        }
    }
}
