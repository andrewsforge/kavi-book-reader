//! Transient search inside an opened FB2, including displayed note fragments.

mod corpus;
mod engine;
mod highlight;
mod input;
#[cfg(target_os = "android")]
mod keyboard;
mod matches;
mod navigation;
mod panel;

use dioxus::prelude::{document, spawn};

/// Whether the opened reader is an FB2 supported by this search entry.
#[must_use]
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn eligible(book: &crate::book_loader::LoadedBook) -> bool {
    matches!(
        book.content.as_ref(),
        Some(crate::book_loader::BookContent::Reflow(reflow))
            if matches!(reflow.format, ebook_engine::book::Format::Fb2 | ebook_engine::book::Format::Fb2Zip)
    )
}

/// Open the source-owned search controls without changing reader typography or layout.
#[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument)]
pub fn open() {
    let labels = serde_json::json!({
        "title": crate::i18n::tr("book_search.title"),
        "placeholder": crate::i18n::tr("book_search.placeholder"),
        "substring": crate::i18n::tr("book_search.substring"),
        "phrase": crate::i18n::tr("book_search.phrase"),
        "run": crate::i18n::tr("book_search.run"),
        "previous": crate::i18n::tr("book_search.previous"),
        "next": crate::i18n::tr("book_search.next"),
        "searching": crate::i18n::tr("book_search.searching"),
        "none": crate::i18n::tr("book_search.none"),
        "beginning": crate::i18n::tr("book_search.beginning"),
        "end": crate::i18n::tr("book_search.end"),
        "failed": crate::i18n::tr("book_search.failed"),
    });
    let channel = "dioxus";
    let script = engine::script();
    let eval = document::eval(&format!(
        "(function(labels,channel){{if(window.__kaviBookSearch){{window.__kaviBookSearch.open(labels,channel);return;}}{script}}})({labels},{channel});"
    ));
    spawn(async move {
        let mut eval = eval;
        while let Ok(message) = eval.recv::<String>().await {
            if message.is_empty() {
                break;
            }
            if message == "hide-keyboard" {
                #[cfg(target_os = "android")]
                if let Err(error) = keyboard::hide() {
                    #[cfg(all(debug_assertions, feature = "trace_logs"))]
                    tracing::error!(%error, "Search keyboard dismissal failed");
                    let _ = error;
                }
            } else {
                #[cfg(all(debug_assertions, feature = "trace_logs"))]
                tracing::trace!(%message, "Book search");
            }
        }
    });
}
