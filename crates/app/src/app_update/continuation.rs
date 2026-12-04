//! Foreground-only continuation of an already owned native operation.

mod notice;
pub(super) use notice::Notice;

use super::{
    coordinator::{self, Inputs},
    error::Error,
    journal::{operation::Operation, phase::Phase},
    native::JournalCommand,
    request,
    transaction::{journal_lineage, ViewState},
};
use dioxus::prelude::*;
use std::time::{Duration, Instant};
use tokio::sync::watch;

/// Android's current notification access, independent of source-install trust.
#[derive(Clone, Copy, Default, PartialEq, Eq, serde::Deserialize)]
#[cfg_attr(feature = "perf_metrics", derive(serde::Serialize))]
#[serde(rename_all = "snake_case")]
pub enum Permission {
    /// No eligible window has returned a sample yet.
    #[default]
    #[serde(skip_deserializing)]
    Loading,
    /// Android enables notices on the dedicated channel.
    Enabled,
    /// An explicit user action can request the Android runtime permission.
    Requestable,
    /// Android or the user has disabled notices.
    Disabled,
    /// Notification access could not be read in the current window.
    #[serde(skip_deserializing)]
    Unavailable,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    id: String,
    generation: u64,
    phase: Phase,
}

impl Entry {
    fn valid(&self) -> bool {
        self.id.len() == 32
            && self
                .id
                .bytes()
                .all(|value| value.is_ascii_digit() || (b'a'..=b'f').contains(&value))
            && self.generation > 0
            && self.generation <= 0x7fff_ffff_ffff_ffff
            && matches!(
                self.phase,
                Phase::Downloaded
                    | Phase::Ready
                    | Phase::Confirmation
                    | Phase::Installed
                    | Phase::Cancelled
                    | Phase::Failed
            )
    }

    fn matches(&self, operation: &Operation) -> bool {
        self.id == operation.id && self.generation == operation.generation
    }
}

/// A read-only native window sample and optional notification entry hint.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Sample {
    permission: Permission,
    #[serde(deserialize_with = "super::state::required_option")]
    entry: Option<Entry>,
}

impl Sample {
    /// Decode one bounded response from the existing JNI lane.
    ///
    /// # Errors
    /// Rejects unrecognized permissions, stale/malformed entry data and native failure.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(super) fn decode(raw: &str) -> Result<Self, Error> {
        #[derive(serde::Deserialize)]
        #[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
        enum Reply {
            Ok(Sample),
            Error { code: Error },
        }
        match serde_json::from_str(raw).map_err(|_| Error::InvalidResponse)? {
            Reply::Ok(sample) if sample.entry.as_ref().is_none_or(Entry::valid) => Ok(sample),
            Reply::Ok(_) => Err(Error::InvalidResponse),
            Reply::Error { code } => Err(code),
        }
    }
}

/// Optional Settings control; never sends a discovery or installer action.
#[derive(Clone, Copy)]
pub(super) struct Controls {
    pub permission: Signal<Permission>,
    pub request: EventHandler<()>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Click {
    epoch: u64,
    expires: Instant,
}

/// The transaction driver's foreground continuation, sharing its bounded JNI lane.
#[derive(Clone)]
pub(super) struct Driver {
    permission: Signal<Permission>,
    changes: watch::Receiver<Option<Click>>,
    sampled: Option<u64>,
    seen: Option<Click>,
}

/// Retain the optional permission and collect one explicit UI action at a time.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) fn install(inputs: watch::Sender<Inputs>) -> Driver {
    let permission = use_signal(Permission::default);
    let (send, changes) = use_hook(|| watch::channel(None));
    let request = use_callback(move |()| {
        let current = inputs.borrow();
        if current.eligible() && *permission.peek() == Permission::Requestable {
            send.send_replace(Some(Click {
                epoch: current.foreground_epoch,
                expires: Instant::now() + Duration::from_secs(2),
            }));
        }
    });
    use_context_provider(|| Controls {
        permission,
        request,
    });
    Driver {
        permission,
        changes,
        sampled: None,
        seen: None,
    }
}

impl Driver {
    /// Qualify a fresh explicit permission click or one sample per foreground interval.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(super) fn next(&mut self, active: bool, epoch: u64, initialized: bool) -> Option<bool> {
        let click = *self.changes.borrow_and_update();
        let fresh = click.filter(|value| Some(*value) != self.seen);
        self.seen = click;
        if !active {
            self.sampled = None;
            return None;
        }
        if fresh.is_some_and(|click| click.epoch == epoch && Instant::now() < click.expires) {
            return Some(true);
        }
        if initialized && self.sampled != Some(epoch) {
            self.sampled = Some(epoch);
            return Some(false);
        }
        None
    }

    /// Wait for a Settings click without polling a permission screen.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(super) fn changed(
        &mut self,
    ) -> impl std::future::Future<Output = Result<(), watch::error::RecvError>> + '_ {
        self.changes.changed()
    }

    /// Resolve a live hint against the same journal before reopening its existing popup.
    #[allow(
        clippy::future_not_send,
        reason = "The retained permission signal and popup owner belong to the Dioxus UI executor"
    )]
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(super) async fn sample(
        &mut self,
        view: SyncSignal<ViewState>,
        inputs: &watch::Receiver<Inputs>,
        epoch: u64,
        prompt: bool,
    ) {
        let result = request::continuation(prompt).await;
        if !current(inputs, epoch) {
            return;
        }
        let previous = *self.permission.peek();
        let permission = result.as_ref().map_or_else(
            |_| {
                if prompt {
                    previous
                } else {
                    Permission::Unavailable
                }
            },
            |sample| sample.permission,
        );
        if previous != permission {
            self.permission.set(permission);
        }
        let opened = match result
            .as_ref()
            .ok()
            .and_then(|sample| sample.entry.as_ref())
        {
            Some(entry) => reopen(view, entry, inputs, epoch).await,
            None => false,
        };
        #[cfg(feature = "perf_metrics")]
        super::observations::storage::continuation(
            prompt,
            result.as_ref().ok().map(|sample| sample.permission),
            opened,
            result.err(),
        );
        #[cfg(not(feature = "perf_metrics"))]
        let _ = opened;
    }
}

fn current(inputs: &watch::Receiver<Inputs>, epoch: u64) -> bool {
    let current = inputs.borrow();
    current.eligible() && current.foreground_epoch == epoch
}

async fn reopen(
    mut view: SyncSignal<ViewState>,
    entry: &Entry,
    inputs: &watch::Receiver<Inputs>,
    epoch: u64,
) -> bool {
    let prior = {
        let view = view.peek();
        if view.pending.is_some() {
            return false;
        }
        view.journal
            .as_ref()
            .and_then(|value| value.as_ref().ok())
            .cloned()
    };
    if prior
        .as_ref()
        .and_then(|journal| journal.operation.as_ref())
        .is_none_or(|operation| !entry.matches(operation))
    {
        return false;
    }
    let Ok(after) = request::journal(JournalCommand::ReconcileInstall).await else {
        return false;
    };
    if !current(inputs, epoch)
        || journal_lineage(prior.as_ref(), &after).is_err()
        || after
            .operation
            .as_ref()
            .is_none_or(|operation| !entry.matches(operation))
    {
        return false;
    }
    {
        let mut state = view.write();
        if state.pending.is_some() {
            return false;
        }
        if prior.as_ref() != Some(&after) {
            state.progress = None;
        }
        state.presented_generation = Some(after.generation);
        state.journal = Some(Ok(after));
        state.reconcile = false;
        state.install_fenced = false;
    }
    coordinator::show_operation().is_ok()
}
