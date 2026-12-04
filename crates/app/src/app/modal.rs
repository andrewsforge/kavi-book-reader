//! Root-owned modal arbitration and commit guards for lower input owners.

#[cfg(target_os = "android")]
pub mod checkpoint;
mod lease;
mod owner;

pub use lease::Lease;
pub use owner::Owner;

use dioxus::prelude::*;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};

const MAX_EPOCH: u64 = 9_007_199_254_740_991;
static NEXT_KEY: AtomicU64 = AtomicU64::new(1);
static STATE: GlobalSignal<State> = Signal::global(State::default);

#[derive(Clone, Copy)]
struct Entry {
    lease: Lease,
    cancel: EventHandler<()>,
}

#[derive(Default)]
struct State {
    active: Option<Entry>,
    waiting: VecDeque<Entry>,
    epoch: u64,
    update_ready: bool,
    checkpoint: Option<u64>,
    install_blocked: bool,
}

impl State {
    fn advance_epoch(&mut self) {
        #[cfg(target_os = "android")]
        if let Some(key) = self.checkpoint {
            checkpoint::invalidate(key);
        }
        self.epoch = self.epoch.saturating_add(1).min(MAX_EPOCH);
    }

    fn take_next(&mut self) -> Option<Entry> {
        if self.epoch >= MAX_EPOCH {
            return None;
        }
        let priority = if self.install_blocked {
            self.waiting
                .iter()
                .position(|pending| self.update_ready && pending.lease.owner == Owner::Update)
        } else {
            self.waiting
                .iter()
                .position(|pending| pending.lease.owner != Owner::Update)
                .or_else(|| self.update_ready.then_some(0))
        };
        priority.and_then(|index| self.waiting.remove(index))
    }
}

#[derive(serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
struct CancelIntent {
    id: String,
    epoch: u64,
}

/// Install the shared DOM controller and project only the selected lease to it.
///
/// This installer belongs in Root, above retry and bootstrap returns. Browser
/// cancellation is checked again against the current Rust presentation before a
/// component's domain callback can run.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn install() {
    use_future(|| async move {
        let mut channel = document::eval(include_str!("modal/host.js"));
        while let Ok(intent) = channel.recv::<CancelIntent>().await {
            let callback = {
                let state = STATE.peek();
                state
                    .active
                    .filter(|entry| state.epoch == intent.epoch && entry.lease.id() == intent.id)
                    .map(|entry| entry.cancel)
            };
            // Domain callbacks may unmount a lease; never call one under the registry borrow.
            if let Some(callback) = callback {
                callback.call(());
            }
            if channel.send(&intent).is_err() {
                #[cfg(all(debug_assertions, feature = "trace_logs"))]
                tracing::debug!("Modal cancellation acknowledgement channel closed");
                break;
            }
        }
    });
    use_effect(|| {
        let (epoch, selected, waiting, checkpoint) = {
            let state = STATE.read();
            #[cfg(feature = "perf_metrics")]
            crate::perf_metrics::record(crate::perf_metrics::Event::ModalOwnership {
                owner: state.active.map(|entry| entry.lease.owner.tag()),
                epoch: state.epoch,
                queued: state.waiting.len(),
            });
            (
                state.epoch,
                state
                    .active
                    .map(|entry| (entry.lease.id(), entry.lease.owner)),
                !state.waiting.is_empty(),
                state.install_blocked || state.checkpoint.is_some(),
            )
        };
        if let Ok(payload) = serde_json::to_string(&(epoch, selected, waiting, checkpoint)) {
            document::eval(&format!(
                "{{const apply=()=>window.__kaviActiveModal?.apply(...{payload});if(window.__kaviActiveModal)apply();else window.addEventListener('kavi:modal-ready',apply,{{once:true}});}}"
            ));
        } else {
            #[cfg(all(debug_assertions, feature = "trace_logs"))]
            tracing::error!("Modal ownership could not be serialized");
        }
    });
}

/// Retain a unique identity and release it on this component's unmount.
///
/// A lease is registered by `Lease::mount`, not during rendering. Exhausted identity
/// space refuses a dialog instead of reusing another owner's identifier.
#[must_use]
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn use_dialog(owner: Owner) -> Option<Lease> {
    let lease = use_hook(move || {
        NEXT_KEY
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |key| {
                key.checked_add(1)
            })
            .ok()
            .map(|key| Lease { key, owner })
    });
    use_drop(move || {
        if let Some(lease) = lease {
            release(lease);
        }
    });
    lease
}

/// Capture the modal epoch before a lower-layer asynchronous input operation.
#[must_use]
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn input_epoch() -> u64 {
    STATE.peek().epoch
}

/// Reject input while a modal owns it, including a fast open/close during an await.
#[must_use]
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn allows_input(epoch: u64) -> bool {
    let state = STATE.peek();
    state.active.is_none()
        && state.checkpoint.is_none()
        && !state.install_blocked
        && state.epoch == epoch
}

/// Observe the active checkpoint or installer hold before admitting reader mutations.
#[must_use]
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn checkpoint_pending() -> bool {
    let state = STATE.read();
    state.checkpoint.is_some() || state.install_blocked
}

/// Subscribe to the selected updater lease, excluding queued and hidden dialogs.
#[cfg(target_os = "android")]
#[must_use]
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn update_selected() -> bool {
    STATE
        .read()
        .active
        .is_some_and(|entry| entry.lease.owner == Owner::Update)
}

/// Reuse the updater's existing foreground/bootstrap input without another poller.
///
/// Losing eligibility hides and retains a requested updater dialog; critical
/// dialogs keep their domain ownership. Returning eligibility never remounts the reader.
#[cfg(target_os = "android")]
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn set_update_ready(ready: bool) {
    if STATE.peek().update_ready == ready {
        return;
    }
    let mut state = STATE.write();
    state.update_ready = ready;
    if !ready && state.checkpoint.is_some() {
        state.advance_epoch();
    }
    if !ready
        && state
            .active
            .is_some_and(|active| active.lease.owner == Owner::Update)
    {
        if let Some(active) = state.active.take() {
            state.waiting.push_front(active);
        }
        state.advance_epoch();
        state.active = state.take_next();
    } else if ready && state.active.is_none() {
        if let Some(next) = state.take_next() {
            state.advance_epoch();
            state.active = Some(next);
        }
    }
}

/// Keep lower input inert after commit admission until Android's outcome is acknowledged.
#[cfg(target_os = "android")]
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn set_install_blocked(blocked: bool) {
    if STATE.peek().install_blocked == blocked {
        return;
    }
    let mut state = STATE.write();
    state.install_blocked = blocked;
    state.advance_epoch();
    if blocked
        && state
            .active
            .is_some_and(|entry| entry.lease.owner != Owner::Update)
    {
        if let Some(active) = state.active.take() {
            state.waiting.push_front(active);
        }
    }
    if state.active.is_none() {
        state.active = state.take_next();
    }
}

fn register(lease: Lease, cancel: EventHandler<()>) {
    let mut state = STATE.write();
    if state.active.is_some_and(|active| active.lease == lease)
        || state.waiting.iter().any(|entry| entry.lease == lease)
    {
        return;
    }
    if state.epoch >= MAX_EPOCH {
        #[cfg(all(debug_assertions, feature = "trace_logs"))]
        tracing::error!("Modal epoch space is exhausted");
        return;
    }
    // Physical deletion, remote deletion, format selection and update: at most four leases.
    if state.waiting.len() + usize::from(state.active.is_some()) >= 4 {
        #[cfg(all(debug_assertions, feature = "trace_logs"))]
        tracing::error!("The bounded modal request queue is full");
        return;
    }
    let entry = Entry { lease, cancel };
    let eligible = if lease.owner == Owner::Update {
        state.update_ready
    } else {
        !state.install_blocked
    };
    if state.active.is_none() && eligible {
        state.advance_epoch();
        state.active = Some(entry);
    } else {
        state.waiting.push_back(entry);
    }
}

fn release(lease: Lease) {
    let mut state = STATE.write();
    if state.active.is_none_or(|active| active.lease != lease) {
        state.waiting.retain(|pending| pending.lease != lease);
        return;
    }
    state.advance_epoch();
    state.active = state.take_next();
}
