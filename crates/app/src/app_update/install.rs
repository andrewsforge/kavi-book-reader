//! Stage before freezing input, then admit exactly one checkpoint-qualified submission.

#![allow(
    clippy::future_not_send,
    reason = "Installer admission retains the reader's Dioxus-local checkpoint until JNI returns"
)]

use super::{
    checkpoint::{self, Proof, Request},
    coordinator::Inputs,
    error::Error,
    journal::{operation::Operation, phase::Phase, Journal},
    native::JournalCommand,
    request,
    transaction::{journal_lineage, ViewState},
};
use crate::app::modal;
use dioxus::prelude::*;
use tokio::sync::{oneshot, watch};

/// The exact native revision and consent selected by a rendered installer action.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Target {
    pub revision: u64,
    pub id: String,
    pub generation: u64,
}

impl Target {
    /// Capture the current operation from the validated native snapshot.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(super) fn selected(journal: &Journal, operation: &Operation) -> Self {
        Self {
            revision: journal.revision,
            id: operation.id.clone(),
            generation: operation.generation,
        }
    }

    /// Admit neither stale clicks nor replacement by a different consent.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(super) fn matches(&self, journal: &Journal, operation: &Operation) -> bool {
        self.revision == journal.revision
            && self.generation == operation.generation
            && self.id == operation.id
    }
}

/// Continue one foreground selection without refetching or altering the accepted APK.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) async fn start(
    mut view: SyncSignal<ViewState>,
    selection: Target,
    checkpoint: Request,
    inputs: &watch::Receiver<Inputs>,
) {
    let Some(initial) = view
        .peek()
        .journal
        .as_ref()
        .and_then(|current| current.as_ref().ok())
        .cloned()
    else {
        finish_error(view, Error::Conflict, false, false);
        return;
    };
    let Some(operation) = initial
        .operation
        .as_ref()
        .filter(|operation| selection.matches(&initial, operation))
    else {
        finish_error(view, Error::Conflict, false, false);
        return;
    };
    let journal = if operation.phase == Phase::Ready {
        match stage(&initial, selection).await {
            Ok(value) => {
                view.write().journal = Some(Ok(value.clone()));
                value
            }
            Err(error) => {
                finish_error(view, error, !known_refusal(error), false);
                return;
            }
        }
    } else {
        initial
    };
    let Some(operation) = journal
        .operation
        .as_ref()
        .filter(|operation| operation.phase == Phase::Checkpointing)
    else {
        view.write().pending = None;
        return;
    };
    if !inputs.borrow().eligible() || !modal::update_selected() {
        finish_error(view, Error::InstallForeground, false, false);
        return;
    }
    let proof = match capture(checkpoint).await {
        Ok(proof) => proof,
        Err(error) => {
            finish_error(view, error, false, false);
            return;
        }
    };
    if !inputs.borrow().eligible() || !modal::update_selected() {
        finish_error(view, Error::InstallForeground, false, false);
        return;
    }
    commit(view, &journal, Target::selected(&journal, operation), proof).await;
}

async fn capture(checkpoint: Request) -> Result<Proof, Error> {
    #[cfg(feature = "perf_metrics")]
    let started = std::time::Instant::now();
    let result: Result<Proof, checkpoint::Error> = async {
        let (send, receive) = oneshot::channel();
        checkpoint.call(send);
        let proof = receive.await.map_err(|_| checkpoint::Error::Bridge)??;
        proof.confirm().await?;
        Ok(proof)
    }
    .await;
    #[cfg(feature = "perf_metrics")]
    checkpoint::record(&result, started.elapsed());
    result.map_err(|_| Error::CheckpointRejected)
}

async fn stage(before: &Journal, selection: Target) -> Result<Journal, Error> {
    #[cfg(feature = "perf_metrics")]
    let started = std::time::Instant::now();
    let result = request::journal(JournalCommand::StageInstall(selection))
        .await
        .and_then(|after| {
            check_reply(before, &after, |phase| {
                matches!(
                    phase,
                    Phase::CreatingSession | Phase::Staging | Phase::Checkpointing | Phase::Failed
                )
            })?;
            Ok(after)
        });
    #[cfg(feature = "perf_metrics")]
    super::observations::storage::installer("stage", &result, started.elapsed());
    result
}

async fn commit(
    mut view: SyncSignal<ViewState>,
    before: &Journal,
    selection: Target,
    proof: Proof,
) {
    let Ok(witness) = proof.witness() else {
        finish_error(view, Error::CheckpointRejected, false, false);
        return;
    };
    #[cfg(feature = "perf_metrics")]
    let started = std::time::Instant::now();
    let result = request::journal(JournalCommand::CommitInstall(selection, witness))
        .await
        .and_then(|after| {
            check_reply(before, &after, Phase::commit_pending)?;
            Ok(after)
        });
    #[cfg(feature = "perf_metrics")]
    super::observations::storage::installer("commit", &result, started.elapsed());
    match result {
        Ok(journal) => {
            modal::set_install_blocked(true);
            let mut state = view.write();
            state.journal = Some(Ok(journal));
            state.pending = None;
            state.reconcile = false;
            state.error = None;
        }
        Err(error) => {
            let uncertain = !known_refusal(error);
            if uncertain {
                modal::set_install_blocked(true);
            }
            finish_error(view, error, uncertain, uncertain);
        }
    }
    // Transfer the input hold without a gap even if the native caller timed out.
    drop(proof);
}

/// Inspect the owned session in foreground; observing can never submit it again.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) async fn refresh(mut view: SyncSignal<ViewState>) {
    let Some(before) = view
        .peek()
        .journal
        .as_ref()
        .and_then(|item| item.as_ref().ok())
        .cloned()
    else {
        return;
    };
    #[cfg(feature = "perf_metrics")]
    let started = std::time::Instant::now();
    let result = request::journal(JournalCommand::ReconcileInstall)
        .await
        .and_then(|after| {
            check_reply(&before, &after, |phase| {
                phase.install_pending() || phase.terminal()
            })?;
            Ok(after)
        });
    #[cfg(feature = "perf_metrics")]
    if result.as_ref().is_ok_and(|value| value != &before)
        || result.as_ref().is_err_and(|error| *error != Error::Busy)
    {
        super::observations::storage::installer("reconcile", &result, started.elapsed());
    }
    match result {
        Ok(journal) => {
            let blocked = journal
                .operation
                .as_ref()
                .is_some_and(|operation| operation.phase.commit_pending());
            let mut state = view.write();
            if journal != before || state.install_fenced {
                state.error = None;
            }
            state.journal = Some(Ok(journal));
            state.reconcile = false;
            state.install_fenced = false;
            drop(state);
            modal::set_install_blocked(blocked);
        }
        Err(Error::Busy) => {}
        Err(error) => {
            let mut state = view.write();
            state.error = Some(error);
            state.reconcile = true;
        }
    }
}

fn check_reply(
    before: &Journal,
    after: &Journal,
    permitted: impl FnOnce(Phase) -> bool,
) -> Result<(), Error> {
    journal_lineage(Some(before), after)?;
    let operation = after.operation.as_ref().ok_or(Error::InvalidResponse)?;
    if before.generation != after.generation || !permitted(operation.phase) {
        return Err(Error::InvalidResponse);
    }
    Ok(())
}

fn finish_error(
    mut view: SyncSignal<ViewState>,
    error: Error,
    reconcile: bool,
    commit_uncertain: bool,
) {
    let mut state = view.write();
    state.pending = None;
    state.error = Some(error);
    state.reconcile |= reconcile;
    state.install_fenced |= commit_uncertain;
}

const fn known_refusal(error: Error) -> bool {
    matches!(
        error,
        Error::Busy
            | Error::CheckpointRejected
            | Error::InstallForeground
            | Error::InstallSourceBlocked
            | Error::InstallSessionUnavailable
            | Error::InstallArtifactChanged
            | Error::SourceCheckUnavailable
            | Error::StaleRelease
            | Error::Conflict
            | Error::InvalidState
    )
}
