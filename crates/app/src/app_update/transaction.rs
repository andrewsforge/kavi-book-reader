//! Root projection of native consent and cancellation; the journal remains Android-owned.

mod driver;

use super::{
    coordinator::{view::View, Inputs, NativeAdmission},
    download::Progress,
    error::Error,
    identity::InstalledIdentity,
    install::Target,
    journal::{phase::Phase, Journal},
    native::JournalCommand,
    request,
    state::candidate::Candidate,
};
use dioxus::prelude::*;
use tokio::sync::watch;

type NativeFacts = (Result<InstalledIdentity, Error>, Result<Journal, Error>);

/// The exact intent attached to a rendered action, not the next value of the release cache.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Intent {
    /// Consent for the displayed immutable candidate and expected empty journal.
    Accept { revision: u64, candidate: Candidate },
    /// Open only Android's source-trust screen for this exact pending consent.
    OpenSourceSettings {
        revision: u64,
        id: String,
        generation: u64,
    },
    /// Cancel an exact operation before installer work, including its owned download.
    Cancel {
        revision: u64,
        id: String,
        generation: u64,
    },
    /// Allow a fresh offer after acknowledging a cancelled or failed download.
    Retire {
        revision: u64,
        id: String,
        generation: u64,
    },
    /// Stage the exact verified APK, then admit its commit only with a fresh checkpoint.
    Install(Target),
    /// Ask Android to show its actual confirmation for this exact committed session.
    OpenInstallConfirmation(Target),
    /// Refresh the native state without repeating an uncertain mutation.
    Reconcile,
}

/// A read-only native snapshot and the outcome of the last requested action.
#[derive(Default)]
pub(super) struct ViewState {
    pub journal: Option<Result<Journal, Error>>,
    pub progress: Option<Progress>,
    /// A consent explicitly given in this root; a cold permission wait stays hidden.
    pub presented_generation: Option<u64>,
    pub pending: Option<Intent>,
    pub error: Option<Error>,
    pub reconcile: bool,
    /// A native commit may have entered even though its caller received no acknowledgement.
    pub install_fenced: bool,
}

impl ViewState {
    /// Keep reader mutations blocked until the admitted installer has a known result.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(super) fn install_blocked(&self) -> bool {
        self.install_fenced
            || self
                .journal
                .as_ref()
                .and_then(|current| current.as_ref().ok())
                .and_then(|journal| journal.operation.as_ref())
                .is_some_and(|operation| operation.phase.commit_pending())
    }
}

/// A single root-owned callback and snapshot shared by all presentations.
#[derive(Clone, Copy)]
pub(super) struct Controls {
    pub view: SyncSignal<ViewState>,
    pub action: EventHandler<Intent>,
}

/// Retain journal presentation across screen changes without writing a Rust journal.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) fn install(native: Resource<NativeFacts>) {
    let mut view = use_signal_sync(ViewState::default);
    let check = use_context::<SyncSignal<View>>();
    let inputs = use_context::<watch::Sender<Inputs>>();
    use_effect(move || {
        if view.peek().journal.is_none() {
            if let Some((_, journal)) = native.read().as_ref() {
                view.write().journal = Some(journal.clone());
            }
        }
    });
    let updates = inputs.clone();
    use_effect(move || {
        let (admission, blocked) = {
            let state = view.read();
            let admission = match state.journal.as_ref() {
                Some(Ok(journal)) if !state.reconcile => {
                    if journal.operation.is_none() && state.pending.is_none() {
                        NativeAdmission::Idle
                    } else {
                        NativeAdmission::Occupied
                    }
                }
                _ => NativeAdmission::Unavailable,
            };
            (admission, state.install_blocked())
        };
        crate::app::modal::set_install_blocked(blocked);
        updates.send_if_modified(|value| {
            if value.native == admission {
                return false;
            }
            value.native = admission;
            true
        });
    });
    let admission = inputs.clone();
    let action = use_callback(move |intent: Intent| {
        // Do not confuse a repeated tap with failure of the command already owned by Root.
        if view.peek().pending.is_some() {
            return;
        }
        let admitted = if admission.borrow().eligible() {
            admit(&intent, &view.peek(), &check.peek(), native.peek().as_ref())
        } else {
            Err(Error::NotReady)
        };
        if let Err(error) = admitted {
            view.write().error = Some(error);
            return;
        }
        let mut state = view.write();
        state.error = None;
        // The root driver drains an in-flight sample before consuming this action.
        state.pending = Some(intent);
    });
    use_context_provider(|| Controls { view, action });
    let checkpoint = use_context::<super::checkpoint::Request>();
    let continuation = super::continuation::install(inputs.clone());
    driver::install(view, inputs, checkpoint, continuation);
}

fn admit(
    intent: &Intent,
    view: &ViewState,
    check: &View,
    native: Option<&NativeFacts>,
) -> Result<(), Error> {
    if matches!(intent, Intent::Reconcile) {
        return Ok(());
    }
    if view.reconcile {
        return Err(Error::Conflict);
    }
    let journal = view
        .journal
        .as_ref()
        .ok_or(Error::NotReady)?
        .as_ref()
        .map_err(|error| *error)?;
    match intent {
        Intent::Accept {
            revision,
            candidate,
        } => {
            let installed = native
                .ok_or(Error::NotReady)?
                .0
                .as_ref()
                .map_err(|error| *error)?;
            candidate.validate()?;
            if candidate.version_code <= installed.version_code {
                return Err(Error::StaleRelease);
            }
            if check.busy || journal.operation.is_some() {
                return Err(Error::Busy);
            }
            if journal.revision != *revision
                || check
                    .offer
                    .as_ref()
                    .is_none_or(|offer| &offer.candidate != candidate)
            {
                return Err(Error::Conflict);
            }
        }
        Intent::Cancel {
            revision,
            id,
            generation,
        }
        | Intent::Retire {
            revision,
            id,
            generation,
        }
        | Intent::OpenSourceSettings {
            revision,
            id,
            generation,
        } => {
            let operation = journal.operation.as_ref().ok_or(Error::Conflict)?;
            if journal.revision != *revision
                || operation.generation != *generation
                || operation.id != *id
            {
                return Err(Error::Conflict);
            }
            let permitted = match intent {
                Intent::Cancel { .. } => operation.phase.can_cancel(),
                Intent::Retire { .. } => operation.phase.terminal(),
                Intent::OpenSourceSettings { .. } => matches!(
                    operation.phase,
                    Phase::Permission | Phase::Ready | Phase::Checkpointing
                ),
                _ => false,
            };
            if !permitted {
                return Err(Error::InvalidState);
            }
        }
        Intent::Install(target) | Intent::OpenInstallConfirmation(target) => {
            let operation = journal.operation.as_ref().ok_or(Error::Conflict)?;
            if !target.matches(journal, operation) {
                return Err(Error::Conflict);
            }
            let allowed = if matches!(intent, Intent::Install(_)) {
                matches!(operation.phase, Phase::Ready | Phase::Checkpointing)
            } else {
                operation.phase == Phase::Confirmation
            };
            if !allowed {
                return Err(Error::InvalidState);
            }
        }
        Intent::Reconcile => {}
    }
    Ok(())
}

async fn execute(mut view: SyncSignal<ViewState>, intent: Intent) {
    let command = match &intent {
        Intent::Accept {
            revision,
            candidate,
        } => JournalCommand::Accept {
            revision: *revision,
            candidate: candidate.clone(),
            notice: Box::new(super::continuation::Notice::localized()),
        },
        Intent::OpenSourceSettings {
            revision,
            id,
            generation,
        } => JournalCommand::OpenSourceSettings {
            revision: *revision,
            id: id.clone(),
            generation: *generation,
        },
        Intent::Cancel {
            revision,
            id,
            generation,
        } => JournalCommand::Cancel {
            revision: *revision,
            id: id.clone(),
            generation: *generation,
        },
        Intent::Retire {
            revision,
            id,
            generation,
        } => JournalCommand::Retire {
            revision: *revision,
            id: id.clone(),
            generation: *generation,
        },
        Intent::OpenInstallConfirmation(target) => {
            JournalCommand::OpenInstallConfirmation(target.clone())
        }
        Intent::Reconcile => JournalCommand::ReconcileInstall,
        Intent::Install(_) => return,
    };
    #[cfg(feature = "perf_metrics")]
    let started = std::time::Instant::now();
    let result = request::journal(command).await.and_then(|journal| {
        verify_reply(
            &intent,
            view.peek()
                .journal
                .as_ref()
                .and_then(|current| current.as_ref().ok()),
            &journal,
        )?;
        Ok(journal)
    });
    #[cfg(feature = "perf_metrics")]
    match intent {
        Intent::OpenSourceSettings { .. } => super::observations::storage::source_settings(&result),
        Intent::OpenInstallConfirmation(_) => {
            super::observations::storage::installer("confirmation", &result, started.elapsed());
        }
        _ => super::observations::storage::native(&result),
    }
    let mut state = view.write();
    state.pending = None;
    state.progress = None;
    match result {
        Ok(journal) => {
            if matches!(intent, Intent::Accept { .. }) {
                state.presented_generation = Some(journal.generation);
            }
            state.journal = Some(Ok(journal));
            state.error = None;
            state.reconcile = false;
            if matches!(intent, Intent::Reconcile) {
                state.install_fenced = false;
            }
        }
        Err(Error::Busy) => {
            // No mutation was admitted; this does not add or clear an existing fence.
            state.error = Some(Error::Busy);
        }
        Err(error)
            if matches!(
                intent,
                Intent::OpenSourceSettings { .. } | Intent::OpenInstallConfirmation(_)
            ) =>
        {
            // Launching system UI neither publishes an install nor changes the native journal.
            state.error = Some(error);
        }
        Err(error) => {
            // A late native acknowledgement is possible. Never retry a write using
            // the old revision; only an explicit snapshot can clear this fence.
            state.error = Some(error);
            state.reconcile = true;
        }
    }
}

fn verify_reply(intent: &Intent, before: Option<&Journal>, after: &Journal) -> Result<(), Error> {
    journal_lineage(before, after)?;
    let acknowledged = match intent {
        Intent::Accept {
            revision,
            candidate,
        } => {
            revision.checked_add(1) == Some(after.revision)
                && before.and_then(|journal| journal.generation.checked_add(1))
                    == Some(after.generation)
                && after.operation.as_ref().is_some_and(|operation| {
                    operation.phase == Phase::Accepted && &operation.candidate == candidate
                })
        }
        Intent::Cancel {
            revision,
            id,
            generation,
        } => before
            .and_then(|journal| journal.operation.as_ref())
            .is_some_and(|previous| {
                let writes = if previous.download_id.is_some() { 2 } else { 1 };
                revision.checked_add(writes) == Some(after.revision)
                    && after.generation == *generation
                    && after.operation.as_ref().is_some_and(|operation| {
                        operation.phase == Phase::Cancelled
                            && operation.id == *id
                            && operation.download_id == previous.download_id
                            && operation.session_id.is_none()
                    })
            }),
        Intent::Retire {
            revision,
            generation,
            ..
        } => {
            revision.checked_add(1) == Some(after.revision)
                && after.generation == *generation
                && after.operation.is_none()
        }
        Intent::OpenSourceSettings { .. } | Intent::OpenInstallConfirmation(_) => {
            before == Some(after)
        }
        Intent::Install(_) => false,
        Intent::Reconcile => true,
    };
    if acknowledged {
        Ok(())
    } else {
        Err(Error::InvalidResponse)
    }
}

/// Check that a newer acknowledgement has not changed the durable operation binding.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) fn journal_lineage(before: Option<&Journal>, after: &Journal) -> Result<(), Error> {
    if before.is_some_and(|journal| {
        journal.revision > after.revision
            || journal.generation > after.generation
            || (journal.revision == after.revision && journal != after)
            || (journal.generation == after.generation && changed_binding(journal, after))
    }) {
        return Err(Error::InvalidResponse);
    }
    Ok(())
}

// A higher revision can advance a phase, not change ownership or resurrect a retired generation.
fn changed_binding(before: &Journal, after: &Journal) -> bool {
    match (&before.operation, &after.operation) {
        (None, Some(_)) => true,
        (Some(previous), Some(current)) => {
            let previous_commit = previous.phase.commit_pending();
            let current_commit = current.phase.commit_pending();
            previous.id != current.id
                || previous.candidate != current.candidate
                || previous.consent_at_ms != current.consent_at_ms
                || previous.notice != current.notice
                || previous
                    .download_id
                    .is_some_and(|id| current.download_id != Some(id))
                || previous
                    .session_id
                    .is_some_and(|id| current.session_id != Some(id))
                || (previous.phase == Phase::Enqueueing
                    && current.phase == Phase::Enqueueing
                    && previous.enqueue_boot_count != current.enqueue_boot_count)
                || (previous.phase == Phase::CreatingSession
                    && current.phase == Phase::CreatingSession
                    && previous.session_boot_count != current.session_boot_count)
                || (previous_commit && !current_commit && !current.phase.terminal())
                || (previous_commit
                    && current_commit
                    && previous.session_boot_count != current.session_boot_count)
                || (previous.install_success_reported
                    && !current.install_success_reported
                    && current
                        .receipt
                        .as_ref()
                        .is_none_or(|receipt| receipt.outcome != "installed"))
                || (previous.phase.terminal() && previous != current)
        }
        (Some(previous), None) => !previous.phase.terminal(),
        (None, None) => false,
    }
}
