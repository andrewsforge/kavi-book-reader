//! Serial storage of the running and newest pending accepted remote payload.

use std::sync::{Arc, Mutex, OnceLock};
use tokio::sync::watch;

use super::CachedBookMeta;

/// Immutable input captured by preparation and queued only after current-owner publication.
pub struct Write {
    pub meta: CachedBookMeta,
    pub bytes: Arc<[u8]>,
}

struct State {
    sequence: u64,
    pending: Option<(u64, Write)>,
    running: bool,
}

static STATE: Mutex<State> = Mutex::new(State {
    sequence: 0,
    pending: None,
    running: false,
});
static IO_ORDER: Mutex<()> = Mutex::new(());
static FAILURES: OnceLock<watch::Sender<u64>> = OnceLock::new();

fn failures() -> &'static watch::Sender<u64> {
    FAILURES.get_or_init(|| watch::channel(0).0)
}

/// Observe storage failures through the existing nonblocking reading-data warning.
#[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument)]
pub fn subscribe() -> watch::Receiver<u64> {
    failures().subscribe()
}

/// Queue accepted bytes without taking the cache I/O lock or waiting for storage.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn enqueue(write: Write) {
    #[cfg(all(debug_assertions, feature = "trace_logs"))]
    let started = std::time::Instant::now();
    let mut state = STATE.lock().unwrap();
    state.sequence += 1;
    let sequence = state.sequence;
    #[cfg(all(debug_assertions, feature = "trace_logs"))]
    tracing::debug!(
        sequence, path = %write.meta.path, size = write.meta.size, mtime = write.meta.mtime,
        bytes = write.bytes.len(), replaced = ?state.pending.as_ref().map(|(seq, _)| seq),
        elapsed_us = started.elapsed().as_micros(), "Remote cache enqueued"
    );
    let replaced = state.pending.replace((sequence, write));
    let start = !state.running;
    state.running = true;
    drop(state);
    drop(replaced);
    if start {
        tokio::task::spawn_blocking(run);
    }
}

fn run() {
    loop {
        let Ok(_io_order) = IO_ORDER.lock() else {
            failures().send_modify(|value| *value += 1);
            return;
        };
        let Some((_sequence, write)) = ({
            let mut state = STATE.lock().unwrap();
            let pending = state.pending.take();
            if pending.is_none() {
                state.running = false;
            }
            pending
        }) else {
            return;
        };
        #[cfg(all(debug_assertions, feature = "trace_logs"))]
        let started = std::time::Instant::now();
        #[cfg(all(debug_assertions, feature = "trace_logs"))]
        tracing::debug!(sequence = _sequence, path = %write.meta.path, "Remote cache write started");
        match super::store_book(&write.meta, &write.bytes) {
            Ok(()) => {
                #[cfg(all(debug_assertions, feature = "trace_logs"))]
                tracing::debug!(
                    sequence = _sequence, path = %write.meta.path,
                    elapsed_us = started.elapsed().as_micros(), "Remote cache stored"
                );
            }
            Err(_error) => {
                failures().send_modify(|count| *count += 1);
                #[cfg(all(debug_assertions, feature = "trace_logs"))]
                tracing::warn!(
                    sequence = _sequence, path = %write.meta.path, error = %_error,
                    elapsed_us = started.elapsed().as_micros(), "Remote cache write failed"
                );
            }
        }
    }
}

/// Invalidate only one matching queued/disk payload after older running storage.
///
/// # Errors
/// Reports ordering/state poison and matching slot removal errors.
/// Called on a blocking worker, never from the UI executor.
#[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument)]
pub fn forget(path: &str) -> std::io::Result<()> {
    let _io_order = IO_ORDER
        .lock()
        .map_err(|_| std::io::Error::other("Remote ordering lock poisoned"))?;
    {
        let mut state = STATE
            .lock()
            .map_err(|_| std::io::Error::other("Remote writer lock poisoned"))?;
        if state
            .pending
            .as_ref()
            .is_some_and(|(_, write)| write.meta.path == path)
        {
            state.pending = None;
        }
    }
    super::forget_book(path)
}
