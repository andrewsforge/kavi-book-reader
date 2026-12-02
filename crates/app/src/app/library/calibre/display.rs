//! Complete shelves retain their source scope while applying explicit browse order.

mod author;
mod grouping;
mod ordering;

use super::Card;
use crate::{
    i18n::tr,
    library::backend::calibre::{catalogue::Page, categories, error::Error, metadata::Record},
};
use dioxus::prelude::*;
use std::sync::Arc;
use tokio::sync::Semaphore;

static PROJECTIONS: Semaphore = Semaphore::const_new(2);

#[derive(Clone, Copy)]
/// Existing browsing layouts, not alternative Calibre-specific navigation modes.
pub(super) enum Kind {
    /// Unchanged API title-sort order for ordinary selected categories.
    Server,
    /// Existing direct-tag series/title ordering.
    Folder,
    /// Author-local verified series drawers and loose books.
    Author,
    /// Numeric volume order for an exact global series selection.
    Series,
}

impl Kind {
    ebook_engine::traceable_const! {
    /// Use the same selected-category policy for load, search and deletion.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(super) fn category(kind: categories::Kind) -> Self {
        match kind {
            categories::Kind::Authors => Self::Author,
            categories::Kind::Series => Self::Series,
            _ => Self::Server,
        }
    }
    }
}

enum Rows {
    Cards(Vec<Arc<Record>>),
    Author(Arc<grouping::Author>),
}

/// Immutable one-query projection; cloned references share the original metadata records.
pub(super) struct Display {
    rows: Rows,
}

/// Prepare once off the UI executor after the complete selected metadata set arrives.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) async fn prepare(page: Arc<Page>, kind: Kind) -> Result<Arc<Display>, Error> {
    let permit = PROJECTIONS
        .acquire()
        .await
        .map_err(|_| Error::Compatibility)?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        #[cfg(feature = "perf_metrics")]
        let started = std::time::Instant::now();
        let display = project(&page.records, kind);
        #[cfg(feature = "perf_metrics")]
        if let Rows::Author(author) = &display.rows {
            crate::perf_metrics::record(crate::perf_metrics::Event::CalibreAuthorShelf {
                operation: page.origin(),
                records: page.records.len(),
                series: author.series.len(),
                loose: author.books.len(),
                duration_us: started.elapsed().as_micros(),
            });
        }
        Arc::new(display)
    })
    .await
    .map_err(|_| Error::Compatibility)
}

fn series_order(a: &Record, b: &Record) -> std::cmp::Ordering {
    let position = |record: &Record| {
        record
            .series_index
            .as_deref()
            .and_then(|s| s.parse::<f64>().ok())
            .unwrap_or(0.0)
    };
    a.card
        .series
        .to_lowercase()
        .cmp(&b.card.series.to_lowercase())
        .then_with(|| position(a).total_cmp(&position(b)))
        .then_with(|| {
            a.card
                .title
                .to_lowercase()
                .cmp(&b.card.title.to_lowercase())
        })
}

fn project(records: &[Arc<Record>], kind: Kind) -> Display {
    let rows = match kind {
        Kind::Author => Rows::Author(Arc::new(grouping::Author::new(records))),
        Kind::Server | Kind::Folder | Kind::Series => {
            // Cheap shared record references retain metadata; sorting never clones BookEntry payloads.
            let mut sorted = Vec::with_capacity(records.len());
            sorted.extend(records.iter().map(Arc::clone));
            if matches!(kind, Kind::Folder) {
                sorted.sort_by(|a, b| series_order(a, b));
            } else if matches!(kind, Kind::Series) {
                ordering::volumes(&mut sorted);
            }
            Rows::Cards(sorted)
        }
    };
    Display { rows }
}

impl PartialEq for Display {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}

#[component]
/// Render complete shelves in API order without inventing alphabet anchors from display titles.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) fn Body(
    page: Arc<Page>,
    display: Arc<Display>,
    show_empty: bool,
    complete: bool,
    filtered: bool,
) -> Element {
    // One density read per mounted complete shelf, not a JS call for every book.
    let density = use_resource(move || async move {
        let mut eval = document::eval("dioxus.send(window.devicePixelRatio);");
        let ratio = eval.recv::<f64>().await.map_err(|_| Error::Compatibility)?;
        if !ratio.is_finite() || !(0.5..=8.0).contains(&ratio) {
            return Err(Error::Compatibility);
        }
        Ok(ratio)
    });
    let density_read = density.read();
    let ratio = density_read.as_ref().copied();
    rsx! {
        div { class: "lib-body", "data-calibre-total": page.total, "data-calibre-complete": complete.to_string(),
            match &display.rows {
                Rows::Cards(cards) => rsx! {
                    {shelf(&page, cards, ratio, show_empty)}
                },
                Rows::Author(author) => rsx! { author::Body {
                    page: Arc::clone(&page), author: Arc::clone(author),
                    ratio, show_empty, complete, filtered,
                } },
            }
        }
    }
}

/// Render existing card owners without cloning their metadata or acquiring books.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
fn shelf(
    page: &Arc<Page>,
    records: &[Arc<Record>],
    ratio: Option<Result<f64, Error>>,
    show_empty: bool,
) -> Element {
    let removed = crate::library::calibre_catalogue::deletion::snapshot();
    rsx! {
        div { class: "lib-shelves",
            if records.is_empty() && show_empty { div { class: "lib-empty", {tr("lib.empty")} } }
            for record in records {
                if !removed.contains_key(record.identity.locator()) {
                    Card { key: "{page.origin()}:{record.identity.locator()}",
                        page: Arc::clone(page), record: Arc::clone(record), anchor: None, ratio }
                }
            }
        }
    }
}
