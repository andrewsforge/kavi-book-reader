//! Source-owned complete shelves and current-access Recent cards.

use crate::{
    i18n::tr,
    library::backend::calibre::{catalogue::Page, covers, error::Error, metadata::Record},
    library_view::shelf::BookCard,
    settings::LibraryDef,
};
use dioxus::prelude::*;
use std::sync::Arc;
mod display;
mod recent;
pub use recent::search as read_search;
pub mod selection;

/// Access-checked Calibre Recent projection; cached private metadata is never displayed first.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn recent_view(entry: crate::library::BookEntry, source: LibraryDef) -> Element {
    rsx! { recent::Card { key: "{source.id}:{source.uri}:{entry.path}", entry, source } }
}

/// Visible preview owner; its resource and account disappear with the page/card.
#[component]
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
fn Card(
    page: Arc<Page>,
    record: Arc<Record>,
    anchor: Option<String>,
    ratio: ReadSignal<Option<Result<f64, Error>>>,
) -> Element {
    let opening = use_context::<crate::book_open::Actions>();
    let deletion = use_context::<super::deletion::calibre::Control>();
    let mut visible = use_signal(|| false);
    let mut css_size = use_signal(|| None::<(f64, f64)>);
    let size = use_memo(move || {
        css_size()
            .zip(ratio().and_then(Result::ok))
            .and_then(|((w, h), ratio)| covers::Size::from_css(w, h, ratio))
    });
    let owner = use_hook(|| (page, record));
    let preview_owner = owner.clone(); // The async resource and render each hold cheap shared page/record references.
    let request = use_resource(move || {
        let size = size();
        let owner = preview_owner.clone(); // Each async preview owns cheap Arc references, not copied metadata or payload.
        async move {
            if let Some(size) = size {
                covers::fetch(&owner.0.session, &owner.1, size).await
            } else {
                Ok(None)
            }
        }
    });
    let mut entry = owner.1.card.clone();
    let cover = request.read();
    if let Some(Ok(value)) = cover.as_ref() {
        entry.cover_url.clone_from(value);
    }
    let failed =
        cover.as_ref().is_some_and(Result::is_err) || ratio().is_some_and(|value| value.is_err());
    let formats = owner
        .1
        .formats
        .iter()
        .map(|format| {
            if format.supported {
                format.name.to_ascii_uppercase()
            } else {
                format!(
                    "{} ({})",
                    format.name.to_ascii_uppercase(),
                    tr(if format.name == "zip" {
                        "calibre.container_check"
                    } else {
                        "calibre.unsupported_format"
                    })
                )
            }
        })
        .collect::<Vec<_>>();
    let caption = Arc::clone(&owner.1); // Activation retains this card's small shared metadata, not its payload.
    rsx! {
        BookCard { entry, anchor, readonly: true, deletable: owner.1.identity.persistent(), formats, series_label: owner.1.series_index.clone(), cover_error: failed, preview_active: visible(),
            on_cover_visible: move |present| { if present != *visible.peek() { visible.set(present); } },
            on_cover_size: move |dimensions| { if Some(dimensions) != *css_size.peek() { css_size.set(Some(dimensions)); } },
            on_open: move |path| opening.open_named.call((path, caption.card.title.clone(), caption.card.authors.clone())), on_delete: deletion.select }
    }
}
