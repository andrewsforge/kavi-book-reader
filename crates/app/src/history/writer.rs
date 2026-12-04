//! One serial history writer with a pending overlay for immediate reopening.

#[cfg(target_os = "android")]
pub mod barrier;
pub mod deletion;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Mutex, OnceLock};

use tokio::sync::watch;

use super::BookPos;
use crate::book_loader::{BookContent, LoadedBook};

/// Captured source kind and its existing process-local identity.
pub type Source = (&'static str, u64);

/// Capture the existing reflow identity or PDF byte allocation identity.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn source(book: &LoadedBook) -> Option<Source> {
    match book.content.as_ref()? {
        BookContent::Reflow(book) => Some(("reflow", book.source_id)),
        BookContent::Fixed(book) => Some(("fixed", book.bytes.as_ptr() as usize as u64)),
    }
}

/// Partial changes preserve the other reading mode and legacy anchor behavior.
#[derive(Clone, Default)]
pub(super) struct Change {
    pub position: BookPos,
    pub anchor: bool,
    pub opened: bool,
    pub checked: bool,
    pub background: Option<super::background::Overrides>,
    pub pdf_view: Option<super::pdf_view::Mode>,
    pub calibre: Option<super::calibre::Entry>,
    pub search:
        Option<std::sync::Arc<crate::library::backend::calibre::metadata::search::cache::Cached>>,
}

impl Change {
    pub(super) const fn metadata_only(&self) -> bool {
        self.search.is_some()
            && !self.opened
            && !self.anchor
            && self.position.page.is_none()
            && self.position.scroll.is_none()
            && self.background.is_none()
            && self.pdf_view.is_none()
            && self.calibre.is_none()
    }
    pub(super) fn apply(&self, pos: &mut BookPos) {
        if self.opened && self.position.content_digest.is_some() {
            if pos
                .reading_digest
                .as_ref()
                .zip(self.position.reading_digest.as_ref())
                .is_some_and(|(old, new)| old != new)
            {
                pos.page = None;
                pos.scroll = None;
                pos.layout_sig = None;
            }
            pos.content_digest.clone_from(&self.position.content_digest);
            pos.reading_digest.clone_from(&self.position.reading_digest);
        }
        if let Some(page) = self.position.page {
            pos.page = Some(page);
        }
        if let Some(scroll) = self.position.scroll {
            pos.scroll = Some(scroll);
        }
        if self.opened {
            pos.opened_unix = self.position.opened_unix;
        }
        if self.anchor {
            pos.text_anchor.clone_from(&self.position.text_anchor);
            pos.layout_version = self.position.layout_version;
            pos.layout_sig.clone_from(&self.position.layout_sig);
        }
    }
}

#[derive(Clone)]
pub(super) struct Pending {
    // Metadata-only updates retain the existing reading source.
    pub source: Source,
    pub sequence: u64,
    pub change: Change,
}

impl Pending {
    fn coalesce(previous: Option<&Self>, sequence: u64, source: Source, change: &Change) -> Self {
        let mut merged = previous.map_or_else(Change::default, |entry| entry.change.clone());
        let owner = if source.0 == "calibre_metadata" {
            previous.map_or(source, |entry| entry.source)
        } else {
            if previous.is_some_and(|entry| entry.source != source) {
                // Do not replay an old source's locator into the newly accepted book.
                merged.position = BookPos::default();
                merged.anchor = false;
                merged.opened = false;
            }
            source
        };
        change.apply(&mut merged.position);
        if change.background.is_some() {
            merged.background.clone_from(&change.background);
        }
        if change.pdf_view.is_some() {
            merged.pdf_view = change.pdf_view;
        }
        if change.calibre.is_some() {
            merged.calibre.clone_from(&change.calibre);
        }
        if change.search.is_some() {
            merged.search.clone_from(&change.search);
        }
        merged.anchor |= change.anchor;
        merged.opened |= change.opened;
        merged.checked |= change.checked;
        Self {
            source: owner,
            sequence,
            change: merged,
        }
    }
}

#[derive(Clone, Copy, Default)]
pub struct Status {
    pub running: bool,
    pub failures: u64,
}

struct State {
    sequence: u64,
    pending: BTreeMap<String, Pending>,
    accepted: BTreeMap<String, Pending>,
    last: Option<(u64, String)>,
    last_committed: u64,
    closing: bool,
    // Position replies cannot revive a deleted path; a newly accepted open releases it.
    forgotten: BTreeSet<String>,
    // A runtime deletion fence is not evidence that the disk cleanup committed.
    unconfirmed_removals: BTreeSet<String>,
    // Logical Calibre fences cover every representation, including late opened=true writes.
    removed_calibre: BTreeSet<String>,
    removed_generation: BTreeMap<String, u64>,
    reopened_sources: BTreeMap<String, Source>,
}

static STATE: Mutex<State> = Mutex::new(State {
    sequence: 0,
    pending: BTreeMap::new(),
    accepted: BTreeMap::new(),
    last: None,
    last_committed: 0,
    closing: false,
    forgotten: BTreeSet::new(),
    unconfirmed_removals: BTreeSet::new(),
    removed_calibre: BTreeSet::new(),
    removed_generation: BTreeMap::new(),
    reopened_sources: BTreeMap::new(),
});
static IO_ORDER: Mutex<()> = Mutex::new(());
static STATUS: OnceLock<watch::Sender<Status>> = OnceLock::new();

fn status() -> &'static watch::Sender<Status> {
    STATUS.get_or_init(|| watch::channel(Status::default()).0)
}

/// Observe completion and failures without polling or waiting on disk in the UI.
#[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument)]
pub fn subscribe() -> watch::Receiver<Status> {
    status().subscribe()
}

pub(super) fn enqueue(path: &str, source: Source, change: &Change) {
    if enqueue_checked(path, source, change).is_none() {
        #[cfg(all(debug_assertions, feature = "trace_logs"))]
        tracing::debug!("History write was not admitted");
    }
}

fn enqueue_checked(path: &str, source: Source, change: &Change) -> Option<u64> {
    if !crate::library::backend::calibre::identity::durable(path) {
        return None;
    }
    #[cfg(all(debug_assertions, feature = "trace_logs"))]
    let started = std::time::Instant::now();
    let mut state = STATE.lock().ok()?;
    if state.closing || deletion::matches_removed(&state.removed_calibre, path) {
        return None;
    }
    let logical = path
        .rsplit_once("/format/")
        .map_or(path, |(logical, _)| logical);
    let expected = state
        .reopened_sources
        .get(logical)
        .copied()
        .unwrap_or(source);
    if source.0 != "calibre_metadata" && expected != source {
        return None;
    }
    let sequence = state.sequence.checked_add(1)?;
    if state.forgotten.contains(path) {
        if !change.opened {
            return None;
        }
        state.forgotten.remove(path);
    }
    state.sequence = sequence;
    if let Some(search) = &change.search {
        // Pending position updates must not replay older fields after metadata enrichment.
        let prefix = format!("{path}/format/");
        let State {
            accepted, pending, ..
        } = &mut *state;
        for values in [accepted, pending] {
            for (_, pending) in values
                .range_mut(prefix.clone()..)
                .take_while(|(key, _)| key.starts_with(&prefix))
            {
                if let Some(entry) = pending
                    .change
                    .calibre
                    .as_mut()
                    .filter(|entry| entry.card.path == path)
                {
                    entry.search = Some(std::sync::Arc::clone(search));
                }
            }
        }
    }
    let pending = Pending::coalesce(state.accepted.get(path), sequence, source, change);
    if change.opened {
        state.last = Some((sequence, path.to_owned()));
    }
    state.accepted.insert(path.to_owned(), pending.clone());
    let _coalesced = state.pending.insert(path.to_owned(), pending).is_some();
    let start = !status().borrow().running;
    if start {
        status().send_modify(|s| s.running = true);
    }
    #[cfg(all(debug_assertions, feature = "trace_logs"))]
    tracing::trace!(
        path,
        ?source,
        sequence,
        coalesced = _coalesced,
        elapsed_us = started.elapsed().as_micros(),
        "History enqueued"
    );
    drop(state);
    if start {
        tokio::task::spawn_blocking(run);
    }
    Some(sequence)
}

/// Enqueue one captured book's backdrop through the existing ordered writer.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn save_background(path: &str, source: Source, value: &super::background::Overrides) {
    enqueue(
        path,
        source,
        &Change {
            // The pending writer owns this small immutable configuration snapshot.
            background: Some(value.clone()),
            ..Change::default()
        },
    );
}

/// Enqueue a captured book's PDF fit mode through the existing ordered writer.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn save_pdf_view(path: &str, source: Source, mode: super::pdf_view::Mode) {
    enqueue(
        path,
        source,
        &Change {
            pdf_view: Some(mode),
            ..Change::default()
        },
    );
}

pub(super) fn pdf_view(path: &str) -> Result<super::pdf_view::Mode, String> {
    if !crate::library::backend::calibre::identity::durable(path) {
        return Ok(super::pdf_view::Mode::default());
    }
    let pending = STATE
        .lock()
        .map_err(|_| "History state lock poisoned".to_owned())?
        .accepted
        .get(path)
        .and_then(|p| p.change.pdf_view);
    let disk = super::pdf_view::disk_load(path);
    let latest = STATE
        .lock()
        .map_err(|_| "History state lock poisoned".to_owned())?
        .accepted
        .get(path)
        .and_then(|p| p.change.pdf_view);
    latest.or(pending).map_or(disk, Ok)
}

pub(super) fn background(path: &str) -> Result<super::background::Overrides, String> {
    if !crate::library::backend::calibre::identity::durable(path) {
        return Ok(super::background::Overrides::default());
    }
    let pending = STATE
        .lock()
        .map_err(|_| "History state lock poisoned".to_owned())?
        .accepted
        .get(path)
        .and_then(|p| p.change.background.clone());
    let disk = super::background::disk_load(path);
    let latest = STATE
        .lock()
        .map_err(|_| "History state lock poisoned".to_owned())?
        .accepted
        .get(path)
        .and_then(|p| p.change.background.clone());
    // The first snapshot covers commit cleanup; the second covers newer edits.
    latest.or(pending).map_or(disk, Ok)
}

pub(super) fn calibre_entries() -> BTreeMap<String, super::calibre::Entry> {
    let Ok(state) = STATE.lock() else {
        return BTreeMap::new();
    };
    calibre_latest(&state.accepted)
}

/// Coalesce only cached human fields; the disk merge requires an existing accepted book.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn save_calibre_search(
    logical: &str,
    search: std::sync::Arc<crate::library::backend::calibre::metadata::search::cache::Cached>,
) {
    enqueue(
        logical,
        ("calibre_metadata", 0),
        &Change {
            search: Some(search),
            ..Change::default()
        },
    );
}

pub(super) fn calibre_search() -> BTreeMap<
    String,
    std::sync::Arc<crate::library::backend::calibre::metadata::search::cache::Cached>,
> {
    STATE
        .lock()
        .map_or_else(|_| BTreeMap::new(), |state| search_latest(&state.accepted))
}

pub(super) fn search_latest(
    batch: &BTreeMap<String, Pending>,
) -> BTreeMap<
    String,
    std::sync::Arc<crate::library::backend::calibre::metadata::search::cache::Cached>,
> {
    let mut values = BTreeMap::new();
    for (path, pending) in batch {
        let candidate = pending
            .change
            .calibre
            .as_ref()
            .map(|entry| (entry.card.path.as_str(), entry.search.clone()))
            .or_else(|| {
                pending
                    .change
                    .search
                    .as_ref()
                    .map(|value| (path.as_str(), Some(std::sync::Arc::clone(value))))
            });
        if let Some((path, search)) = candidate {
            let slot = values
                .entry(path.to_owned())
                .or_insert_with(|| (pending.sequence, search.clone()));
            if slot.0 < pending.sequence {
                *slot = (pending.sequence, search);
            }
        }
    }
    values
        .into_iter()
        .filter_map(|(path, (_, value))| value.map(|value| (path, value)))
        .collect()
}

pub(super) fn calibre_latest(
    batch: &BTreeMap<String, Pending>,
) -> BTreeMap<String, super::calibre::Entry> {
    let mut latest: BTreeMap<String, (u64, super::calibre::Entry)> = BTreeMap::new();
    for pending in batch.values() {
        if let Some(entry) = &pending.change.calibre {
            let slot = latest
                .entry(entry.card.path.clone())
                .or_insert_with(|| (pending.sequence, entry.clone()));
            if slot.0 < pending.sequence {
                *slot = (pending.sequence, entry.clone());
            }
        }
    }
    latest
        .into_iter()
        .map(|(path, (_, entry))| (path, entry))
        .collect()
}

fn run() {
    loop {
        let Ok(_io_order) = IO_ORDER.lock() else {
            status().send_modify(|value| {
                value.failures += 1;
                value.running = false;
            });
            return;
        };
        let (batch, last) = {
            let mut state = STATE.lock().unwrap();
            if state.pending.is_empty() {
                status().send_modify(|s| s.running = false);
                return;
            }
            let last = state
                .last
                .as_ref()
                .filter(|(sequence, _)| *sequence > state.last_committed)
                .cloned();
            (std::mem::take(&mut state.pending), last)
        };
        let result = super::commit(&batch, last.as_ref().map(|(_, path)| path.as_str()));
        let mut state = STATE.lock().unwrap();
        match result {
            Ok(()) => {
                if let Some((sequence, _)) = last {
                    state.last_committed = sequence;
                }
                for (path, pending) in batch {
                    if state
                        .accepted
                        .get(&path)
                        .is_some_and(|p| p.sequence == pending.sequence)
                    {
                        state.accepted.remove(&path);
                    }
                }
                drop(state);
            }
            Err(_error) => {
                drop(state);
                // Retain failed accepted values for reopening and the next update of that path.
                status().send_modify(|s| s.failures += 1);
                #[cfg(all(debug_assertions, feature = "trace_logs"))]
                for (path, pending) in batch {
                    tracing::warn!(
                        path, source = ?pending.source, sequence = pending.sequence,
                        error = %_error, "History write failed"
                    );
                }
            }
        }
    }
}

/// Forget one path after running writes and before any queued rewrite.
///
/// # Errors
/// Reports poisoned ordering/state locks and native database cleanup failures.
/// Run only on a blocking worker; no UI callback waits on this I/O boundary.
#[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument)]
pub fn forget(path: &str) -> Result<(), String> {
    let _io_order = IO_ORDER
        .lock()
        .map_err(|_| "History ordering lock poisoned".to_owned())?;
    {
        let mut state = STATE
            .lock()
            .map_err(|_| "History state lock poisoned".to_owned())?;
        state.sequence += 1;
        state.forgotten.insert(path.to_owned());
        state.unconfirmed_removals.insert(path.to_owned());
        state.pending.remove(path);
        state.accepted.remove(path);
        if state.last.as_ref().is_some_and(|(_, value)| value == path) {
            state.last = None;
        }
    }
    super::forget_disk(path)?;
    STATE
        .lock()
        .map_err(|_| "History state lock poisoned".to_owned())?
        .unconfirmed_removals
        .remove(path);
    Ok(())
}

pub(super) fn position(path: &str) -> Option<BookPos> {
    loop {
        let (sequence, pending) = {
            let state = STATE.lock().unwrap();
            (state.sequence, state.accepted.get(path).cloned())
        };
        let disk = super::disk_position(path);
        // A retained snapshot covers commit cleanup; a newer enqueue requires a fresh read.
        if STATE.lock().unwrap().sequence != sequence {
            continue;
        }
        let Some(pending) = pending else { return disk };
        let mut pos = disk.unwrap_or_default();
        pending.change.apply(&mut pos);
        #[cfg(all(debug_assertions, feature = "trace_logs"))]
        tracing::trace!(
            path, source = ?pending.source, sequence = pending.sequence,
            page = ?pos.page, scroll = ?pos.scroll, "History pending restore"
        );
        return Some(pos);
    }
}

pub(super) fn last_book() -> Option<String> {
    let last = STATE.lock().unwrap().last.clone();
    if let Some((_, path)) = last {
        return Some(path);
    }
    let disk = super::disk_last_book();
    STATE
        .lock()
        .unwrap()
        .last
        .as_ref()
        .map(|(_, path)| path.clone())
        .or(disk)
}

/// Stop accepting new updates and asynchronously drain those accepted before window close.
#[cfg(not(any(target_os = "android", target_os = "ios")))]
#[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument)]
pub async fn shutdown() {
    STATE.lock().unwrap().closing = true;
    let mut status = subscribe();
    loop {
        if !status.borrow_and_update().running {
            break;
        }
        if status.changed().await.is_err() {
            break;
        }
    }
    #[cfg(all(debug_assertions, feature = "trace_logs"))]
    tracing::debug!(
        failures = status.borrow().failures,
        "History drain finished"
    );
}
