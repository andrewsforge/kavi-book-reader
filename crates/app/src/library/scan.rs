//! Recursive walk of the library folder, streaming the books found.
//!
//! The scan does NOT accumulate the whole list until the end: every book read
//! goes to the channel right away — the UI fills the shelves as the walk
//! proceeds (cache hits arrive instantly, new books — as the covers are
//! parsed). The walk is recursive, to the full nesting depth.

use std::collections::HashSet;
use std::path::Path;
use std::time::UNIX_EPOCH;

use tokio::sync::mpsc::UnboundedSender;

use super::{cache_get, cache_get_any, cache_put, thumb_from_bytes, BookEntry};
use crate::i18n::tr;

/// Extensions of book files that make it into the library. `pdf` is fixed-layout
/// (opened by the P-013 reader, not parsed by `ebook-engine`); its metadata/cover
/// come from a PDF-specific path, not the lazy ebook reader.
const EXTS: &[&str] = &["fb2", "fb3", "epub", "txt", "md", "zip", "pdf"];

/// Recursively walk the `root` folder, streaming each book to `tx` as it is
/// read. Returns the set of found paths — the caller uses it to clean up the
/// cache ([`super::prune_cache`]) and to remove books deleted from disk from the list.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip(tx))
)]
#[must_use]
pub fn scan_stream(root: &str, lib_id: u32, tx: &UnboundedSender<BookEntry>) -> HashSet<String> {
    let mut found = HashSet::new();
    walk(Path::new(root), Path::new(root), lib_id, tx, &mut found);
    #[cfg(all(debug_assertions, feature = "trace_logs"))]
    tracing::debug!("scan finished: found {} books", found.len());
    found
}

fn walk(
    dir: &Path,
    root: &Path,
    lib_id: u32,
    tx: &UnboundedSender<BookEntry>,
    found: &mut HashSet<String>,
) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        #[cfg(all(debug_assertions, feature = "trace_logs"))]
        tracing::warn!("directory not readable: {}", dir.display());
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            walk(&path, root, lib_id, tx, found);
        } else if is_book(&path) {
            if let Some(book) = read_entry(&path, root, lib_id) {
                found.insert(book.path.clone());
                // The receiver closed (the library was closed) — stop the walk.
                if tx.send(book).is_err() {
                    return;
                }
            }
        }
    }
}

fn is_book(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| EXTS.contains(&e.to_ascii_lowercase().as_str()))
}

/// The file name looks like a book (by extension) — for network listings (P-011).
#[must_use]
pub fn is_book_name(name: &str) -> bool {
    name.rsplit_once('.')
        .is_some_and(|(_, ext)| EXTS.contains(&ext.to_ascii_lowercase().as_str()))
}

/// Read a single book: metadata + cover preview (honoring the mtime-based cache).
fn read_entry(path: &Path, root: &Path, lib_id: u32) -> Option<BookEntry> {
    let md = std::fs::metadata(path).ok()?;
    let mtime = md
        .modified()
        .ok()?
        .duration_since(UNIX_EPOCH)
        .ok()?
        .as_secs();
    let size = md.len();
    let path_str = path.to_string_lossy().into_owned();

    if let Some(mut cached) = cache_get(&path_str, mtime, size) {
        let mut dirty = false;
        // The book was opened before the last_open field existed (P-009) — a
        // one-time pull of the time from the reading history, so the "Read"
        // shelf sees it right away, not after the next open.
        if cached.last_open == 0 {
            if let Some(opened) = history_opened(&cached.path) {
                cached.last_open = opened;
                dirty = true;
            }
        }
        // The book belongs to the library whose root is being scanned (P-010).
        if cached.library_id != lib_id {
            cached.library_id = lib_id;
            dirty = true;
        }
        if dirty {
            cache_put(&cached);
        }
        return Some(cached);
    }

    // Lazy reading, like SMB (uniform behaviour): metadata from the head/zip,
    // the cover from the tail/zip — without reading the whole file (on a cache miss).
    let meta = super::local_lazy::meta(path);
    let title = meta
        .as_ref()
        .and_then(|m| m.title.clone())
        .or_else(|| path.file_stem().map(|s| s.to_string_lossy().into_owned()))
        .unwrap_or_else(|| tr("common.untitled"));
    let authors = meta.as_ref().map_or_else(String::new, |m| {
        m.authors
            .iter()
            .map(ebook_engine::dom::Author::display_name)
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(", ")
    });
    let (series, series_num) = super::series_of(meta.as_ref().and_then(|m| m.sequence.as_ref()));
    let cover_url =
        super::local_lazy::cover(path, meta.as_ref()).and_then(|b| thumb_from_bytes(&b));
    let folder = path
        .parent()
        .and_then(|p| p.strip_prefix(root).ok())
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();

    // Recreating the entry (a new book or the file changed): the open
    // properties do not depend on the file contents — we carry them over from
    // the previous entry, for "prehistoric" ones — a pull from the reading history.
    let prev = cache_get_any(&path_str);
    let mut last_open = prev.as_ref().map_or(0, |p| p.last_open);
    // id — from the current scan's root (the book resides in THIS library, P-010).
    let library_id = lib_id;
    if last_open == 0 {
        last_open = history_opened(&path_str).unwrap_or(0);
    }

    let entry = BookEntry {
        path: path_str,
        title,
        authors,
        series,
        series_num,
        cover_url,
        pdf_enriched: false,
        cover_src: super::CoverSrc::None, // locally the cover is already loaded above
        folder,
        mtime,
        size,
        last_open,
        library_id,
        cache_v: super::CACHE_SCHEMA,
    };
    cache_put(&entry);
    Some(entry)
}

/// The last open time from the reading history (0/None — never opened).
fn history_opened(path: &str) -> Option<u64> {
    let opened = crate::history::position(path)?.opened_unix;
    (opened > 0).then_some(opened)
}
