//! Logical Calibre Recent metadata; positions stay in the existing format-keyed history.

pub mod deletion;

use crate::library::backend::calibre::metadata::search::cache::Cached;
use crate::{
    book_loader::LoadedBook,
    library::{backend::calibre::identity::Locator, BookEntry},
};
use redb::{ReadableTable, TableDefinition};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::Arc;

const RECORDS: TableDefinition<&str, &str> = TableDefinition::new("calibre_books");

/// Small accepted reading record, never source credentials or downloaded book bytes.
#[derive(Clone, Serialize, Deserialize)]
pub struct Entry {
    /// Logical UUID-backed shelf card; session-only cards are never stored.
    pub card: BookEntry,
    /// Explicit selected representation.
    pub format: String,
    /// Exact content digest used for pagination invalidation.
    pub digest: String,
    /// Reflow text identity, separate from the exact byte/cache validator.
    #[serde(default)]
    pub reading_digest: Option<String>,
    /// Human search fields only; absent in history written before scoped Read search.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub search: Option<Arc<Cached>>,
}

pub(super) fn write(
    write: &redb::WriteTransaction,
    entry: &Entry,
) -> Result<(), Box<dyn std::error::Error>> {
    let json = serde_json::to_string(entry)?;
    write
        .open_table(RECORDS)?
        .insert(entry.card.path.as_str(), json.as_str())?;
    Ok(())
}

#[derive(Deserialize)]
struct CardOnly {
    card: BookEntry,
}

fn disk() -> BTreeMap<String, BookEntry> {
    super::with_db(|db| {
        let read = db.begin_read().ok()?;
        let table = read.open_table(RECORDS).ok()?;
        let mut entries = BTreeMap::new();
        for (key, value) in table.iter().ok()?.flatten() {
            if let Ok(entry) = serde_json::from_str::<CardOnly>(value.value()) {
                entries.insert(key.value().to_owned(), entry.card);
            }
        }
        Some(entries)
    })
    .unwrap_or_default()
}

fn entries() -> BTreeMap<String, BookEntry> {
    // Snapshot before/after I/O covers writer commit cleanup and newer accepted opens.
    let first = super::writer::calibre_entries();
    let mut entries = disk();
    entries.extend(first.into_iter().map(|(path, entry)| (path, entry.card)));
    entries.extend(
        super::writer::calibre_entries()
            .into_iter()
            .map(|(path, entry)| (path, entry.card)),
    );
    entries
}

/// Last explicit format for one logical book, including an uncommitted accepted open.
#[must_use]
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn selected(logical: &str) -> Option<String> {
    let first = super::writer::calibre_entries().remove(logical);
    let disk = super::with_db(|db| {
        let read = db.begin_read().ok()?;
        let table = read.open_table(RECORDS).ok()?;
        let value = table.get(logical).ok()??;
        serde_json::from_str::<Entry>(value.value()).ok()
    });
    super::writer::calibre_entries()
        .remove(logical)
        .or(first)
        .or(disk)
        .map(|entry| entry.format)
}

/// One Recent card per UUID; removed sources are excluded without deleting their reading state.
#[must_use]
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn recent(libraries: &[crate::settings::LibraryDef]) -> Vec<BookEntry> {
    let mut cards = Vec::new();
    for (_, mut card) in entries() {
        let Ok(key) = Locator::parse(&card.path) else {
            continue;
        };
        let root = key.source.locator();
        if let Some(library) = libraries.iter().find(|lib| lib.uri == root) {
            card.library_id = library.id;
            cards.push(card);
        }
    }
    cards
}

/// Record a successful current document through the existing serial writer and pending overlay.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn touch(book: &LoadedBook) -> Option<BookEntry> {
    let (Some(path), Some(source)) = (book.path.as_deref(), super::writer::source(book)) else {
        return None;
    };
    if book.calibre.is_none() {
        super::touch(path, source);
        return None;
    }
    if !crate::library::backend::calibre::identity::durable(path) {
        return None;
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |time| time.as_secs());
    let mut entry = book.calibre.clone(); // The writer owns only this small metadata snapshot.
    if let Some(entry) = &mut entry {
        entry.card.last_open = now;
    }
    let card = entry.as_ref().map(|entry| entry.card.clone());
    super::writer::enqueue(
        path,
        source,
        &super::writer::Change {
            position: super::BookPos {
                opened_unix: now,
                content_digest: book.calibre.as_ref().map(|entry| entry.digest.clone()),
                reading_digest: book
                    .calibre
                    .as_ref()
                    .and_then(|entry| entry.reading_digest.clone()),
                ..super::BookPos::default()
            },
            opened: true,
            calibre: entry,
            ..super::writer::Change::default()
        },
    );
    card
}

/// Update only the accepted logical card; opening never rereads the whole Calibre history.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn update_recent(entries: &mut Vec<BookEntry>, card: BookEntry) {
    entries.retain(|entry| entry.path != card.path);
    entries.insert(0, card);
}

pub(super) fn merge_search(
    write: &redb::WriteTransaction,
    logical: &str,
    search: Arc<Cached>,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut table = write.open_table(RECORDS)?;
    let entry = table.get(logical)?.and_then(|value| {
        match serde_json::from_str::<Entry>(value.value()) {
            Ok(entry) => Some(entry),
            Err(error) => {
                #[cfg(all(debug_assertions, feature = "trace_logs"))]
                tracing::warn!(%error, "Skipping unreadable optional Calibre search enrichment");
                #[cfg(not(all(debug_assertions, feature = "trace_logs")))]
                drop(error);
                None
            }
        }
    });
    if let Some(mut entry) = entry {
        entry.search = Some(search);
        let json = serde_json::to_string(&entry)?;
        table.insert(logical, json.as_str())?;
    }
    Ok(())
}

/// Load only demanded accepted-book fields on a blocking worker, including newer pending metadata.
///
/// # Errors
/// Reports unavailable history storage and bounded-snapshot overflow; never creates history rows.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn search_fields(
    cards: &[BookEntry],
    cancelled: impl Fn() -> bool,
) -> Result<
    Vec<crate::library::backend::calibre::metadata::search::cache::Prepared>,
    crate::library::backend::calibre::error::Error,
> {
    use crate::library::backend::calibre::error::Error;
    use crate::library::backend::calibre::metadata::search::cache::Cached;
    let first = super::writer::calibre_search();
    let read = if cards
        .iter()
        .any(|card| crate::library::backend::calibre::is_locator(&card.path))
    {
        Some(
            super::database()
                .map_err(|_| Error::Storage)?
                .begin_read()
                .map_err(|_| Error::Storage)?,
        )
    } else {
        None
    };
    let table = match read.as_ref().map(|read| read.open_table(RECORDS)) {
        Some(Ok(table)) => Some(table),
        None | Some(Err(redb::TableError::TableDoesNotExist(_))) => None,
        Some(Err(_)) => return Err(Error::Storage),
    };
    let latest = super::writer::calibre_search();
    let mut fields = Vec::with_capacity(cards.len());
    let mut bytes = 0_usize;
    for card in cards {
        if cancelled() {
            return Err(Error::SourceChanged);
        }
        let mut value = None;
        if let Some(table) = &table {
            if crate::library::backend::calibre::is_locator(&card.path) {
                if let Some(row) = table.get(card.path.as_str()).map_err(|_| Error::Storage)? {
                    if row.value().len() <= 8_388_608 {
                        value = serde_json::from_str::<Entry>(row.value())
                            .ok()
                            .filter(|entry| entry.card.path == card.path)
                            .and_then(|entry| entry.search);
                    }
                }
            }
        }
        let value = latest
            .get(&card.path)
            .or_else(|| first.get(&card.path))
            .or(value.as_ref());
        let prepared = Cached::prepare(value.map(AsRef::as_ref), card);
        bytes = bytes.saturating_add(prepared.bytes);
        if bytes > 134_217_728 {
            return Err(Error::ScopeLimit);
        }
        fields.push(prepared);
    }
    Ok(fields)
}
