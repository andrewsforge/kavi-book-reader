//! Mobile library folder selection: an overlay browser of the device's directories.
//!
//! There is no native folder-picker dialog in the webview, and SAF trees don't get
//! along with the `std::fs` scanner — hence a simple custom browser: a list of
//! subfolders, "up", "Pick this folder". Requires "all files" access (see `storage`).

use dioxus::prelude::*;

use crate::i18n::tr;

/// Subfolders of the directory (sorted), hidden ones skipped.
fn subdirs(dir: &str) -> Vec<String> {
    let mut out: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().is_dir())
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| !n.starts_with('.'))
        .collect();
    out.sort_by_key(|n| n.to_lowercase());
    out
}

/// Folder selection overlay: tree navigation + confirming the current one.
#[component]
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn DirSelect(
    start: String,
    on_pick: EventHandler<String>,
    on_close: EventHandler<()>,
) -> Element {
    let mut cur = use_signal(|| start.clone());
    let dirs = subdirs(&cur());
    let cur_path = cur();
    let parent = std::path::Path::new(&cur_path)
        .parent()
        .filter(|p| p.to_string_lossy().len() >= "/storage".len())
        .map(|p| p.to_string_lossy().into_owned());

    rsx! {
        div { class: "picker-shade", onclick: move |_| on_close.call(()) }
        div { class: "picker-sheet",
            div { class: "picker-head",
                span { class: "picker-title", "{cur_path}" }
                button { class: "picker-close", onclick: move |_| on_close.call(()), "✕" }
            }
            div { class: "picker-list",
                if let Some(up) = parent {
                    button { class: "picker-opt", onclick: move |_| cur.set(up.clone()), {format!("↑ {}", tr("lib.up"))} }
                }
                for name in dirs {
                    {
                        let next = format!("{cur_path}/{name}");
                        rsx! {
                            button { class: "picker-opt", key: "{name}",
                                onclick: move |_| cur.set(next.clone()),
                                "📁 {name}"
                            }
                        }
                    }
                }
            }
            div { class: "picker-foot",
                button { class: "set-btn", onclick: move |_| { on_pick.call(cur()); on_close.call(()); },
                    {tr("libset.pick_folder")} }
            }
        }
    }
}
