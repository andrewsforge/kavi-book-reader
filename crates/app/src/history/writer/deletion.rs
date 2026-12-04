//! Serialized recovery receipts and exact logical/representation history cleanup.

use super::{IO_ORDER, STATE};
use crate::history::calibre::deletion::{self as disk, Receipt};
use crate::library::backend::calibre::identity::Locator;
use std::collections::BTreeSet;

pub(super) fn matches_removed(removed: &BTreeSet<String>, path: &str) -> bool {
    let logical = path
        .rsplit_once("/format/")
        .map_or(path, |(logical, _)| logical);
    removed.contains(logical)
}

/// Persist the exact intent before a destructive request; never sends a request.
///
/// # Errors
/// Reports ordering/storage failure; the caller must not send after a failed intent write.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn intent(value: &Receipt) -> Result<(), String> {
    let _order = IO_ORDER
        .lock()
        .map_err(|_| "History ordering lock poisoned".to_owned())?;
    let write = super::super::database()?
        .begin_write()
        .map_err(|e| e.to_string())?;
    disk::intent(&write, value)?;
    write.commit().map_err(|e| e.to_string())
}

/// Durably record a validated server success; local history remains until cleanup commits.
///
/// # Errors
/// Reports missing/replaced intent or persistence failure. Never retry the server write.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn confirm(value: &Receipt) -> Result<(), String> {
    let _order = IO_ORDER
        .lock()
        .map_err(|_| "History ordering lock poisoned".to_owned())?;
    let write = super::super::database()?
        .begin_write()
        .map_err(|e| e.to_string())?;
    disk::confirm(&write, value)?;
    write.commit().map_err(|e| e.to_string())
}

/// Retire only an explicitly refused/unsent unresolved attempt, retaining all reading data.
///
/// # Errors
/// Reports a replaced/confirmed intent or storage failure.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn refused(value: &Receipt) -> Result<(), String> {
    let _order = IO_ORDER
        .lock()
        .map_err(|_| "History ordering lock poisoned".to_owned())?;
    let write = super::super::database()?
        .begin_write()
        .map_err(|e| e.to_string())?;
    disk::retire(&write, value, false)?;
    write.commit().map_err(|e| e.to_string())
}

/// Cancel every queued write for one logical book, then atomically forget all stored formats.
/// The fence survives a failed cleanup and rejects late metadata/position/open publications.
/// Run only on a blocking worker after the App has stopped the matching reader/opening owner.
///
/// # Errors
/// Reports invalid evidence, ordering or database failure; the confirmed receipt is retained.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn cleanup(value: &Receipt) -> Result<usize, String> {
    let _order = IO_ORDER
        .lock()
        .map_err(|_| "History ordering lock poisoned".to_owned())?;
    let write = super::super::database()?
        .begin_write()
        .map_err(|e| e.to_string())?;
    if disk::stored(&write, value)?.phase != disk::Phase::Confirmed {
        return Err("Deletion is not confirmed".to_owned());
    }
    {
        let mut state = STATE
            .lock()
            .map_err(|_| "History state lock poisoned".to_owned())?;
        state.sequence = state.sequence.wrapping_add(1);
        state.removed_calibre.insert(value.logical.clone());
        state.unconfirmed_removals.insert(value.logical.clone());
        let generation = state.sequence;
        state
            .removed_generation
            .insert(value.logical.clone(), generation);
        state.reopened_sources.remove(&value.logical);
        let matches = |path: &str| {
            path == value.logical
                || path
                    .strip_prefix(&value.logical)
                    .is_some_and(|suffix| suffix.starts_with("/format/"))
        };
        state.pending.retain(|path, _| !matches(path));
        state.accepted.retain(|path, _| !matches(path));
        if state.last.as_ref().is_some_and(|(_, path)| matches(path)) {
            state.last = None;
        }
    }
    let removed = disk::cleanup(&write, value)?;
    write.commit().map_err(|e| e.to_string())?;
    STATE
        .lock()
        .map_err(|_| "History state lock poisoned".to_owned())?
        .unconfirmed_removals
        .remove(&value.logical);
    #[cfg(feature = "perf_metrics")]
    crate::perf_metrics::record(crate::perf_metrics::Event::LibraryCatalog {
        operation: "calibre_remove",
        rows: removed as u64,
    });
    Ok(removed)
}

/// Check a runtime terminal fence before adopting older Recent snapshots.
///
/// # Errors
/// Reports poisoned history state instead of silently reviving deleted records.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn filter_recent(entries: &mut Vec<crate::library::BookEntry>) -> Result<(), String> {
    let state = STATE
        .lock()
        .map_err(|_| "History state lock poisoned".to_owned())?;
    entries.retain(|entry| !matches_removed(&state.removed_calibre, &entry.path));
    Ok(())
}

/// Stamp a pending disk read so a deletion cannot be hidden by a later legitimate reopening.
///
/// # Errors
/// Reports poisoned writer state.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn generation() -> Result<u64, String> {
    Ok(STATE
        .lock()
        .map_err(|_| "History state lock poisoned".to_owned())?
        .sequence)
}

/// Reject only rows deleted after this disk read began, before merging newly accepted opens.
///
/// # Errors
/// Reports poisoned writer state.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn filter_read(
    entries: &mut Vec<crate::library::BookEntry>,
    generation: u64,
) -> Result<(), String> {
    let state = STATE
        .lock()
        .map_err(|_| "History state lock poisoned".to_owned())?;
    entries.retain(|entry| {
        state
            .removed_generation
            .get(&entry.path)
            .is_none_or(|deleted| *deleted <= generation)
    });
    Ok(())
}

/// Release a terminal fence only for a newly authorized accepted opening, not any save.
/// Old opening publishers must already have been invalidated by the App owner.
///
/// # Errors
/// Reports invalid logical identity or poisoned state.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn reopened(logical: &str, source: super::Source) -> Result<(), String> {
    let key = Locator::parse(logical).map_err(|_| "Invalid reopened identity".to_owned())?;
    if key.uuid.is_none() || key.format.is_some() {
        return Err("Invalid reopened identity".to_owned());
    }
    let mut state = STATE
        .lock()
        .map_err(|_| "History state lock poisoned".to_owned())?;
    if state.removed_generation.contains_key(logical) {
        state.removed_calibre.remove(logical);
        state.reopened_sources.insert(logical.to_owned(), source);
    }
    drop(state);
    Ok(())
}
