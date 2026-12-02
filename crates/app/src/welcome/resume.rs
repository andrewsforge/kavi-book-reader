//! Welcome resume routing and final position capture before closing a book.

use crate::book_loader::{BookContent, LoadedBook};
use crate::history;
use dioxus::prelude::*;

/// Select one welcome destination without treating an opening error as missing history.
pub enum Destination {
    /// Resume the last successfully opened book through the normal loader.
    Book(String),
    /// Open current shelves when no book has been read yet.
    Library,
    /// Configure the first library when neither history nor a library exists.
    Settings,
}

/// Resolve the three-way swipe fallback; library configuration is not network availability.
#[must_use]
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn destination(last: Option<String>, has_libraries: bool) -> Destination {
    last.filter(|path| !path.is_empty()).map_or(
        if has_libraries {
            Destination::Library
        } else {
            Destination::Settings
        },
        Destination::Book,
    )
}

#[derive(serde::Deserialize)]
struct Position {
    page: Option<u32>,
    scroll: Option<f64>,
    anchor: Option<String>,
    signature: Option<String>,
}

fn same_book(a: &LoadedBook, b: &LoadedBook) -> bool {
    if a.path != b.path {
        return false;
    }
    match (&a.content, &b.content) {
        (Some(BookContent::Reflow(a)), Some(BookContent::Reflow(b))) => a.source_id == b.source_id,
        (Some(BookContent::Fixed(a)), Some(BookContent::Fixed(b))) => {
            std::sync::Arc::ptr_eq(&a.bytes, &b.bytes)
        }
        _ => false,
    }
}

/// Snapshot the mounted reading position before executing the existing close action.
/// A late snapshot cannot close or update a replacement book.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn close(loaded: Signal<LoadedBook>, mut closing: Signal<bool>, on_closed: Callback<()>) {
    if *closing.peek() {
        return;
    }
    let book = loaded.peek().clone();
    closing.set(true);
    spawn(async move {
        let result = document::eval(
            r"
            const reader=document.querySelector('.reader:not(.welcome-screen)');
            if(!reader)return null;
            if(reader.classList.contains('scroll'))return {scroll:window.scrollY};
            const pag=window.__kaviPag,pages=pag?.currentPages?.();
            if(!pages||pages.layout_waiting)return null;
            return {page:pag.fixed?window.__kaviPdfBridge?.currentPage:pages.left,
                anchor:pages.anchor||null,signature:pages.sig||null};
        ",
        )
        .join::<Option<Position>>()
        .await;
        if !same_book(&book, &loaded.peek()) {
            closing.set(false);
            return;
        }
        if let (Some(path), Some(source), Ok(Some(position))) =
            (book.path.as_deref(), history::writer::source(&book), result)
        {
            if let Some(y) = position.scroll.filter(|y| y.is_finite() && *y >= 0.0) {
                history::save_scroll(path, source, y);
            }
            if let Some(page) = position.page.filter(|page| *page > 0) {
                if let Some(signature) = position.signature {
                    history::save_page_anchor(
                        path,
                        source,
                        page,
                        position.anchor,
                        ebook_engine::linebreak::LAYOUT_VERSION,
                        signature,
                    );
                } else {
                    history::save_page(path, source, page);
                }
            }
            #[cfg(all(debug_assertions, feature = "trace_logs"))]
            tracing::trace!(
                page = position.page,
                scroll = position.scroll,
                "Captured close position"
            );
        }
        closing.set(false);
        on_closed.call(());
    });
}
