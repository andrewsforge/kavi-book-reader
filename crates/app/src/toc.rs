//! Table-of-contents panel and display of dynamic page numbers.

use std::collections::BTreeMap;
use std::collections::HashSet;
use std::sync::Arc;

use dioxus::prelude::*;
use ebook_engine::dom::TocEntry;

use crate::i18n::tr;

/// Page numbers of table-of-contents entries: `href -> number | null`.
pub type TocPages = BTreeMap<String, Option<u32>>;

/// Table-of-contents panel: a glass center modal styled like the settings panel
/// (10% inset from the window edges, a `.set-head` header, the list as an inset card).
/// Entries with sub-entries collapse/expand on a tap on the row
/// (the chevron rotates); navigation to the section itself is a tap on the page
/// number. Leaf entries navigate on a tap anywhere on the row.
#[component]
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn TocDrawer(
    open: bool,
    toc: Arc<[TocEntry]>,
    pages: TocPages,
    on_close: EventHandler<()>,
    on_navigate: EventHandler<String>,
) -> Element {
    // Expanded parent entries (indices in the flat toc); lives between
    // panel openings — the component is not unmounted, and by default everything
    // is collapsed to the top level.
    let mut expanded = use_signal(HashSet::<usize>::new);

    if !open {
        return rsx! {};
    }

    // Flat toc with levels → visibility from collapsed ancestors + presence of children.
    let n = toc.len();
    let mut visible = Vec::with_capacity(n);
    let mut has_kids = Vec::with_capacity(n);
    {
        let exp = expanded.read();
        let mut hide_deeper: Option<u8> = None;
        for i in 0..n {
            let lv = toc[i].level;
            if let Some(h) = hide_deeper {
                if lv > h {
                    visible.push(false);
                    has_kids.push(toc.get(i + 1).is_some_and(|e| e.level > lv));
                    continue;
                }
                hide_deeper = None;
            }
            visible.push(true);
            let kids = toc.get(i + 1).is_some_and(|e| e.level > lv);
            has_kids.push(kids);
            if kids && !exp.contains(&i) {
                hide_deeper = Some(lv);
            }
        }
    }

    rsx! {
        div { class: "menu-shade", onclick: move |_| on_close.call(()) }
        section { class: "toc-sheet",
            div { class: "set-head",
                div { class: "set-title", {tr("toc.title")} }
                button { class: "set-done", onclick: move |_| on_close.call(()), {tr("common.close")} }
            }
            div { class: "sheet-scroll",
                if toc.is_empty() {
                    div { class: "toc-empty", {tr("toc.empty")} }
                } else {
                    nav { class: "set-card toc-card",
                        for (index, entry) in toc.iter().enumerate() {
                            if visible[index] {
                                {
                                    let indent = indent_px(entry.level);
                                    let page = page_label(pages.get(&entry.href));
                                    let item_href = entry.href.clone();
                                    let nav_href = item_href.clone();
                                    let page_href = item_href.clone();
                                    let title = entry.title.as_str();
                                    let kids = has_kids[index];
                                    let is_open = expanded.read().contains(&index);

                                    rsx! {
                                        button {
                                            key: "{index}:{item_href}",
                                            class: "toc-item",
                                            style: "padding-left: {indent}px;",
                                            onclick: move |_| {
                                                if kids {
                                                    let mut e = expanded.write();
                                                    if !e.remove(&index) {
                                                        e.insert(index);
                                                    }
                                                } else {
                                                    on_navigate.call(nav_href.clone());
                                                }
                                            },
                                            span {
                                                class: if is_open { "toc-chev open" } else { "toc-chev" },
                                                visibility: if kids { "visible" } else { "hidden" },
                                                svg {
                                                    view_box: "0 0 10 16",
                                                    width: "10",
                                                    height: "16",
                                                    path {
                                                        d: "M2 2l6 6-6 6",
                                                        fill: "none",
                                                        stroke: "currentColor",
                                                        stroke_width: "2.2",
                                                        stroke_linecap: "round",
                                                        stroke_linejoin: "round",
                                                    }
                                                }
                                            }
                                            span { class: "toc-title", "{title}" }
                                            span {
                                                class: "toc-page",
                                                onclick: move |e| {
                                                    e.stop_propagation();
                                                    on_navigate.call(page_href.clone());
                                                },
                                                "{page}"
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[must_use]
fn indent_px(level: u8) -> u16 {
    16 + u16::from(level.saturating_sub(1)) * 18
}

#[must_use]
fn page_label(page: Option<&Option<u32>>) -> String {
    match page {
        Some(Some(page)) => page.to_string(),
        Some(None) | None => "—".to_owned(),
    }
}
