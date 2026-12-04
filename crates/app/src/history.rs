//! Reading history: per-book positions and the "last opened" one.
//!
//! A separate embedded DB `history.redb` in the profile. The key is the book path
//! (for the built-in mobile one — a synthetic `builtin:*`), the value is
//! [`BookPos`]: page (paged mode), scroll offset (scroll mode),
//! last-open time. The "last book" is in the `meta` table.

pub mod background;
pub mod calibre;
pub mod pdf_view;
pub mod writer;

use std::path::PathBuf;
use std::sync::OnceLock;
use writer::{Change, Source};

use redb::{Database, ReadableTable, TableDefinition};
use serde::{Deserialize, Serialize};

const BOOKS: TableDefinition<&str, &str> = TableDefinition::new("books");
const META: TableDefinition<&str, &str> = TableDefinition::new("meta");
const LAST: &str = "last";

/// Reading position of one book.
// Not `Copy`: `text_anchor`/`layout_sig` are owned strings.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct BookPos {
    /// Number of the left page of the spread (1-based) in paged mode.
    #[serde(default)]
    pub page: Option<u32>,
    /// Vertical scroll offset in px.
    #[serde(default)]
    pub scroll: Option<f64>,
    /// Unix time of the last open (history of "ever opened").
    #[serde(default)]
    pub opened_unix: u64,
    /// Content anchor: a short snapshot of the visible page's text (UTF-8 chars,
    /// paged mode) used to re-locate the same passage after a re-pagination.
    #[serde(default)]
    pub text_anchor: Option<String>,
    /// Renderer version (`LAYOUT_VERSION`) under which `page`/`text_anchor` were captured.
    #[serde(default)]
    pub layout_version: Option<u32>,
    /// Pagination signature (same factors as the pagination cache key) at capture
    /// time; an equal current signature means the saved `page` is still exact.
    #[serde(default)]
    pub layout_sig: Option<String>,
    /// Calibre content identity at the last accepted open; absent for local/SMB history.
    #[serde(default)]
    pub content_digest: Option<String>,
    /// Reflow text identity; metadata-only server updates do not reset reading state.
    #[serde(default)]
    pub reading_digest: Option<String>,
}

fn db_path() -> Option<PathBuf> {
    Some(crate::settings::profile_dir()?.join("history.redb"))
}

/// Readers and the single writer share redb's exclusive process-wide handle.
static DB: OnceLock<Result<Database, String>> = OnceLock::new();

fn database() -> Result<&'static Database, String> {
    DB.get_or_init(|| {
        let path = db_path().ok_or_else(|| "History profile is unavailable".to_owned())?;
        Database::create(path).map_err(|error| error.to_string())
    })
    .as_ref()
    .map_err(Clone::clone)
}

fn with_db<T>(f: impl FnOnce(&Database) -> Option<T>) -> Option<T> {
    f(database().ok()?)
}

/// The book's position, if it has ever been opened.
#[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument)]
#[must_use]
pub fn position(path: &str) -> Option<BookPos> {
    if !crate::library::backend::calibre::identity::durable(path) {
        return None;
    }
    writer::position(path)
}

fn disk_position(path: &str) -> Option<BookPos> {
    with_db(|db| {
        let read = db.begin_read().ok()?;
        let table = read.open_table(BOOKS).ok()?;
        let value = table.get(path).ok()??;
        serde_json::from_str(value.value()).ok()
    })
}

fn commit(
    batch: &std::collections::BTreeMap<String, writer::Pending>,
    last: Option<&str>,
) -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(all(debug_assertions, feature = "trace_logs"))]
    let started = std::time::Instant::now();
    let write = database()?.begin_write()?;
    {
        let mut table = write.open_table(BOOKS)?;
        for (path, pending) in batch {
            if pending.change.metadata_only() {
                continue;
            }
            let mut pos: BookPos = if let Some(value) = table.get(path.as_str())? {
                let decoded = serde_json::from_str(value.value());
                if pending.change.checked {
                    decoded?
                } else {
                    decoded.unwrap_or_default()
                }
            } else {
                BookPos::default()
            };
            pending.change.apply(&mut pos);
            let json = serde_json::to_string(&pos)?;
            table.insert(path.as_str(), json.as_str())?;
            if let Some(background) = &pending.change.background {
                self::background::write(&write, path, background)?;
            }
            if let Some(mode) = pending.change.pdf_view {
                self::pdf_view::write(&write, path, mode)?;
            }
        }
        for entry in writer::calibre_latest(batch).values() {
            self::calibre::write(&write, entry)?;
        }
        for (logical, search) in writer::search_latest(batch) {
            self::calibre::merge_search(&write, &logical, search)?;
        }
        if let Some(last) = last {
            write.open_table(META)?.insert(LAST, last)?;
        }
    }
    write.commit()?;
    #[cfg(all(debug_assertions, feature = "trace_logs"))]
    for (path, pending) in batch {
        tracing::trace!(path, source = ?pending.source, sequence = pending.sequence,
            page = ?pending.change.position.page, scroll = ?pending.change.position.scroll,
            last_open_updated = last.is_some(), elapsed_us = started.elapsed().as_micros(), "History committed");
    }
    Ok(())
}

/// Remove one persisted history record and only its matching last-book reference.
///
/// Called under the history writer's I/O ordering boundary.
fn forget_disk(path: &str) -> Result<(), String> {
    let write = database()?
        .begin_write()
        .map_err(|error| error.to_string())?;
    {
        let mut books = write.open_table(BOOKS).map_err(|error| error.to_string())?;
        books.remove(path).map_err(|error| error.to_string())?;
        let mut meta = write.open_table(META).map_err(|error| error.to_string())?;
        let matches = meta
            .get(LAST)
            .map_err(|error| error.to_string())?
            .is_some_and(|value| value.value() == path);
        if matches {
            meta.remove(LAST).map_err(|error| error.to_string())?;
        }
        background::forget(&write, path)?;
        pdf_view::forget(&write, path)?;
    }
    write.commit().map_err(|error| error.to_string())
}

/// Record the page (every page turn in paged mode).
#[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument)]
pub fn save_page(path: &str, source: Source, page: u32) {
    writer::enqueue(
        path,
        source,
        &Change {
            position: BookPos {
                page: Some(page),
                ..BookPos::default()
            },
            ..Change::default()
        },
    );
}

/// Record the page plus the content anchor and the layout signature it was
/// captured under (paged reflow mode). The anchor lets the reader re-locate the
/// same text after a re-pagination instead of trusting a now-shifted page number.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip(anchor, layout_sig))
)]
pub fn save_page_anchor(
    path: &str,
    source: Source,
    page: u32,
    anchor: Option<String>,
    layout_version: u32,
    layout_sig: String,
) {
    writer::enqueue(
        path,
        source,
        &Change {
            position: BookPos {
                page: Some(page),
                text_anchor: anchor,
                layout_version: Some(layout_version),
                layout_sig: Some(layout_sig),
                ..BookPos::default()
            },
            anchor: true,
            ..Change::default()
        },
    );
}

/// Enqueue the accepted scroll offset without waiting for disk.
#[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument)]
pub fn save_scroll(path: &str, source: Source, y: f64) {
    writer::enqueue(
        path,
        source,
        &Change {
            position: BookPos {
                scroll: Some(y),
                ..BookPos::default()
            },
            ..Change::default()
        },
    );
}

/// Mark a book as opened: write to history + the "last book".
#[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument)]
pub fn touch(path: &str, source: Source) {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or_default();
    writer::enqueue(
        path,
        source,
        &Change {
            position: BookPos {
                opened_unix: now,
                ..BookPos::default()
            },
            opened: true,
            ..Change::default()
        },
    );
}

/// Path of the last opened book.
#[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument)]
#[must_use]
pub fn last_book() -> Option<String> {
    writer::last_book()
}

fn disk_last_book() -> Option<String> {
    with_db(|db| {
        let read = db.begin_read().ok()?;
        let table = read.open_table(META).ok()?;
        Some(table.get(LAST).ok()??.value().to_owned())
    })
}

/// The entire reading history (path → position), most recently opened first.
/// Stored from the first time each book is opened; the list UI is a future
/// ticket, so the function is not called yet.
#[allow(dead_code)]
#[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument)]
#[must_use]
pub fn all() -> Vec<(String, BookPos)> {
    with_db(|db| {
        let read = db.begin_read().ok()?;
        let table = read.open_table(BOOKS).ok()?;
        let mut out = Vec::new();
        if let Ok(iter) = table.iter() {
            for (key, value) in iter.flatten() {
                if let Ok(pos) = serde_json::from_str::<BookPos>(value.value()) {
                    out.push((key.value().to_owned(), pos));
                }
            }
        }
        out.sort_by_key(|(_, p)| std::cmp::Reverse(p.opened_unix));
        Some(out)
    })
    .unwrap_or_default()
}
