//! A short reader-input hold independent of presentation mount and native Back.

use super::{Owner, State, MAX_EPOCH, NEXT_KEY, STATE};
use dioxus::prelude::*;
use std::sync::atomic::{AtomicU64, Ordering};

static LIVE: AtomicU64 = AtomicU64::new(0);

/// Invalidate only the matching input hold before changing its presentation epoch.
pub(super) fn invalidate(key: u64) {
    let _ = LIVE.compare_exchange(key, 0, Ordering::AcqRel, Ordering::Acquire);
}

/// The exact input hold identity safe to verify from the bounded native worker.
#[derive(Clone, Copy)]
pub struct Witness(u64);

impl Witness {
    /// Reject a released hold or any intervening presentation epoch change.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(crate) fn current(self) -> bool {
        LIVE.load(Ordering::Acquire) == self.0
    }
}

/// One exact checkpoint hold, released on cancellation, failure or completion.
pub struct Hold {
    state: Signal<State>,
    key: u64,
    epoch: u64,
}

/// Hold lower-layer input without adding a dialog or closing the reader.
#[must_use]
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn acquire() -> Option<Hold> {
    let mut signal = STATE.signal();
    let mut state = signal.try_write().ok()?;
    if !state.update_ready
        || state.install_blocked
        || state.checkpoint.is_some()
        || state.epoch > MAX_EPOCH - 2
        || state
            .active
            .is_some_and(|entry| entry.lease.owner != Owner::Update)
    {
        return None;
    }
    let key = NEXT_KEY
        .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |key| {
            key.checked_add(1)
        })
        .ok()?;
    state.advance_epoch();
    state.checkpoint = Some(key);
    LIVE.store(key, Ordering::Release);
    let epoch = state.epoch;
    drop(state);
    Some(Hold {
        state: signal,
        key,
        epoch,
    })
}

impl Hold {
    ebook_engine::traceable_const! {
        /// Capture this hold's identity without moving its local signal off the UI owner.
        #[must_use]
        #[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument(skip_all))]
        pub(crate) fn witness(&self) -> Witness { Witness(self.key) }
    }

    ebook_engine::traceable_const! {
        /// Epoch expected by the actual browser capture after its input hold is applied.
        #[must_use]
        #[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument(skip_all))]
        pub fn epoch(&self) -> u64 { self.epoch }
    }

    /// Confirm the same hold, foreground and presentation epoch before authorization.
    #[must_use]
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn current(&self) -> bool {
        self.state.try_peek().is_ok_and(|state| {
            state.checkpoint == Some(self.key) && state.update_ready && state.epoch == self.epoch
        })
    }
}

impl Drop for Hold {
    fn drop(&mut self) {
        let state = self.state;
        let key = self.key;
        invalidate(key);
        if !release(state, key) && dioxus::core::Runtime::try_current().is_some() {
            // An overlapping synchronous borrow ends before the next root turn.
            dioxus::core::spawn_forever(async move {
                if !release(state, key) {
                    #[cfg(all(debug_assertions, feature = "trace_logs"))]
                    tracing::debug!("Checkpoint hold was unavailable at root teardown");
                }
            });
        }
    }
}

fn release(mut signal: Signal<State>, key: u64) -> bool {
    let Ok(mut state) = signal.try_write() else {
        return false;
    };
    if state.checkpoint == Some(key) {
        state.checkpoint = None;
        state.advance_epoch();
    }
    true
}
