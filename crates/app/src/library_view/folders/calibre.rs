//! Atomic tag/tree and demanded-book snapshots, with nearest-existing-tag recovery.

use crate::{
    app::calibre_selection::{self, Snapshot, State as Selection},
    i18n::tr,
    library::backend::calibre::{source::Source, tags::tree::Path},
    settings::LibraryDef,
};
use dioxus::prelude::*;
use std::sync::Arc;

/// Stage tags and the selected membership together; failures retain a complete same-account view.
#[component]
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn Folders(
    source: ReadSignal<LibraryDef>,
    encoded: ReadSignal<String>,
    selection: Selection,
    on_folder: EventHandler<String>,
    #[props(default)] blocked: bool,
) -> Element {
    let state = selection;
    use_effect(move || {
        if let Some(snapshot) = state.navigation_for(&calibre_selection::View::Folder(encoded())) {
            if let (Ok(transport), Some(path)) = (Source::parse(&source().uri), &snapshot.path) {
                if let Ok(normalized) = path.encode(&transport) {
                    if normalized != encoded() {
                        on_folder.call(normalized);
                    }
                }
            }
        }
    });
    rsx! { div { class: "lib-body", style: "flex-direction:column", "aria-busy": state.loading().to_string(),
        "data-library-unavailable": (state.data().is_none() && !state.loading()).to_string(),
        {state.notice()}
        div { hidden: state.pending(),
            if let Some(snapshot) = state.data() { Contents { source: source(), snapshot, on_folder, blocked } }
        }
    } }
}

#[component]
fn Contents(
    source: LibraryDef,
    snapshot: Arc<Snapshot>,
    on_folder: EventHandler<String>,
    blocked: bool,
) -> Element {
    let Some(tree) = &snapshot.tree else {
        return rsx! {};
    };
    let transport = Source::parse(&source.uri)?;
    let path = snapshot.path.clone().unwrap_or_else(Path::default);
    let Some(node) = tree.node(&path) else {
        return rsx! {};
    };
    let encoded = path.encode(&transport)?;
    let crumb = if path.segments().is_empty() {
        tr("calibre.category.tags")
    } else {
        path.segments().join(" / ")
    };
    let up = path
        .parent()
        .map(|path| path.encode(&transport))
        .transpose()?;
    rsx! {
        div { class: "lib-folders", "data-calibre-folder": encoded,
            div { class: "lib-path",
                if let Some(up) = up { button { class: "lib-up", disabled: blocked, onclick: move |_| on_folder.call(up.clone()), "↑ ", {tr("lib.up")} } }
                span { class: "lib-crumb", "{crumb}" }
            }
            div { class: "set-hint", style: "padding:8px 12px;white-space:normal", {tr(if path.segments().is_empty() { "calibre.root_books" } else { "calibre.direct_books" })} }
            div { class: "lib-drawers",
                for (name, child) in &node.children {
                    if snapshot.matches.as_ref().is_none_or(|matches| matches.tag_branches.contains(child)) {
                    { let destination = child.encode(&transport)?;
                      let count = snapshot.matches.as_ref().map_or_else(|| tree.node(child).map_or(0, |node| node.count), |matches| matches.tags.get(child).copied().unwrap_or(0));
                      rsx! { button { key: "{destination}", class: "lib-drawer", disabled: blocked, "data-tag-count": count,
                        onclick: move |_| on_folder.call(destination.clone()),
                        div { class: "lib-drawer-label", span { "{name} · {count}" } } div { class: "lib-drawer-knob" }
                      } }
                    } }
                }
            }
            {calibre_selection::books(&snapshot, snapshot.matches.is_none() && path.segments().is_empty() && node.children.is_empty())}
        }
    }
}
