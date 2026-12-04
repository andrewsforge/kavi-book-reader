//! Serialize explicit actions and foreground download observations in the root lane.

use super::{execute, journal_lineage, Intent, ViewState};
use crate::app::modal;
use crate::app_update::{
    checkpoint::Request,
    continuation,
    coordinator::Inputs,
    download::Report,
    error::Error,
    install::{refresh as refresh_install, start as start_install},
    journal::phase::Phase,
    native::JournalCommand,
    request,
};
use dioxus::prelude::*;
use std::time::Duration;
use tokio::{sync::watch, time::Instant};

const PROGRESS_INTERVAL: Duration = Duration::from_secs(1);

#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Wake {
    selected: bool,
    pending: bool,
    initialized: bool,
    target: Option<(u64, Phase)>,
}

/// Wake on foreground, one explicit intent, or selected update lease changes.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) fn install(
    view: SyncSignal<ViewState>,
    inputs: watch::Sender<Inputs>,
    checkpoint: Request,
    continuation: continuation::Driver,
) {
    let (wake, changes) = use_hook(|| watch::channel(Wake::default()));
    use_effect(move || {
        let selected = modal::update_selected();
        let next = {
            let state = view.read();
            Wake {
                selected,
                pending: state.pending.is_some(),
                initialized: state.journal.is_some(),
                target: target(&state, selected),
            }
        };
        wake.send_if_modified(|previous| {
            if *previous == next {
                return false;
            }
            *previous = next;
            true
        });
    });
    use_future(move || {
        run(
            view,
            inputs.subscribe(),
            changes.clone(),
            checkpoint,
            continuation.clone(),
        )
    });
}

fn target(view: &ViewState, selected: bool) -> Option<(u64, Phase)> {
    if view.reconcile
        && (!view.install_blocked() || view.error == Some(Error::PersistenceUncertain))
    {
        return None;
    }
    let journal = view.journal.as_ref()?.as_ref().ok()?;
    let phase = journal.operation.as_ref()?.phase;
    match phase {
        Phase::Accepted
        | Phase::Permission
        | Phase::CancellingDownload
        | Phase::Downloaded
        | Phase::Verifying => Some((journal.revision, phase)),
        Phase::Enqueueing | Phase::Downloading if selected => Some((journal.revision, phase)),
        phase if phase.install_pending() => Some((journal.revision, phase)),
        _ => None,
    }
}

#[allow(
    clippy::future_not_send,
    reason = "The serialized operation owns the local checkpoint callback and input hold"
)]
async fn run(
    mut view: SyncSignal<ViewState>,
    mut inputs: watch::Receiver<Inputs>,
    mut changes: watch::Receiver<Wake>,
    checkpoint: Request,
    mut continuation: continuation::Driver,
) {
    let mut serviced = None;
    let mut settled = None;
    let mut due = Instant::now();
    loop {
        let (active, epoch) = {
            let state = inputs.borrow_and_update();
            (state.eligible(), state.foreground_epoch)
        };
        let Wake {
            selected,
            initialized,
            ..
        } = *changes.borrow_and_update();
        let pending = view.peek().pending.clone();
        if let Some(mut intent) = pending {
            if view.peek().reconcile && !matches!(intent, Intent::Reconcile) {
                // A failed observation can fence a click queued while it was draining.
                view.write().pending = None;
            } else if let Intent::Install(selection) = intent {
                start_install(view, selection, checkpoint, &inputs).await;
            } else if qualify_cancel(&view.peek(), &mut intent, settled) {
                execute(view, intent).await;
            } else {
                let mut state = view.write();
                state.pending = None;
                state.error = Some(Error::Conflict);
            }
            serviced = None;
            settled = None;
            continue;
        }
        if let Some(prompt) = continuation.next(active, epoch, initialized) {
            continuation.sample(view, &inputs, epoch, prompt).await;
            continue;
        }
        let current = if active {
            target(&view.peek(), selected)
        } else {
            None
        };
        let mut periodic = false;
        if let Some((revision, phase)) = current {
            periodic = phase == Phase::Downloading
                || (selected && matches!(phase, Phase::Committing | Phase::Confirmation))
                || view.peek().install_fenced;
            if serviced != current || (periodic && Instant::now() >= due) {
                let checked = if phase.install_pending() {
                    refresh_install(view).await;
                    None
                } else {
                    observe(view, revision, phase).await
                };
                // A recovered ID can already carry a queried sample for its new phase.
                serviced = checked.or(current);
                settled = current;
                due = Instant::now() + PROGRESS_INTERVAL;
                continue;
            }
        } else {
            serviced = None;
            settled = None;
            if view.peek().progress.is_some() {
                view.write().progress = None;
            }
        }
        tokio::select! {
            result = changes.changed() => if result.is_err() { break; },
            result = inputs.changed() => if result.is_err() { break; },
            result = continuation.changed() => if result.is_err() { break; },
            () = tokio::time::sleep_until(due), if periodic => {},
        }
    }
}

// Qualify an already queued cancel after the single observation it had to wait for.
// This is not a retry after JNI admission or a change to the consented generation.
fn qualify_cancel(view: &ViewState, intent: &mut Intent, settled: Option<(u64, Phase)>) -> bool {
    let Intent::Cancel {
        revision,
        id,
        generation,
    } = intent
    else {
        return true;
    };
    let Some(journal) = view
        .journal
        .as_ref()
        .and_then(|current| current.as_ref().ok())
    else {
        return false;
    };
    if journal.revision == *revision {
        return true;
    }
    let Some((observed, phase)) = settled else {
        return false;
    };
    let Some(operation) = &journal.operation else {
        return false;
    };
    let eligible = observed == *revision
        && journal.generation == *generation
        && operation.id == *id
        && matches!(
            (phase, operation.phase),
            (Phase::Accepted, Phase::Permission | Phase::Downloading)
                | (Phase::Permission, Phase::Downloading)
                | (Phase::Downloading, Phase::Downloaded)
                | (Phase::Downloaded, Phase::Verifying)
                | (Phase::Verifying, Phase::Ready)
        );
    if eligible {
        *revision = journal.revision;
    }
    eligible
}

async fn observe(
    mut view: SyncSignal<ViewState>,
    revision: u64,
    phase: Phase,
) -> Option<(u64, Phase)> {
    #[cfg(feature = "perf_metrics")]
    let started = std::time::Instant::now();
    #[cfg(all(debug_assertions, feature = "trace_logs"))]
    tracing::debug!(revision, ?phase, "Advancing the owned Android update");
    let preparing = matches!(phase, Phase::Downloaded | Phase::Verifying);
    let reply = if preparing {
        request::journal(JournalCommand::VerifyDownload { revision })
            .await
            .map(|journal| Report {
                journal,
                progress: None,
                checked_row: false,
            })
    } else {
        request::observe_download(revision).await
    };
    let result = reply.and_then(|report| {
        validate_observation(&view.peek(), revision, phase, &report)?;
        Ok(report)
    });
    #[cfg(feature = "perf_metrics")]
    if preparing {
        crate::app_update::observations::storage::verification(phase, &result, started.elapsed());
    } else {
        crate::app_update::observations::storage::download(phase, &result, started.elapsed());
    }
    let mut state = view.write();
    match result {
        Ok(report) => {
            let checked = report
                .journal
                .operation
                .as_ref()
                .filter(|operation| report.checked_row && operation.phase == Phase::Downloading)
                .map(|operation| (report.journal.revision, operation.phase));
            state.journal = Some(Ok(report.journal));
            state.progress = report.progress;
            checked
        }
        Err(error) => {
            state.progress = None;
            state.error = Some(error);
            state.reconcile = true;
            None
        }
    }
}

fn validate_observation(
    view: &ViewState,
    revision: u64,
    phase: Phase,
    report: &Report,
) -> Result<(), Error> {
    let before = view
        .journal
        .as_ref()
        .and_then(|current| current.as_ref().ok())
        .ok_or(Error::InvalidState)?;
    if before.revision != revision
        || before.generation != report.journal.generation
        || before
            .operation
            .as_ref()
            .is_none_or(|operation| operation.phase != phase)
    {
        return Err(Error::Conflict);
    }
    journal_lineage(Some(before), &report.journal)?;
    let next = report
        .journal
        .operation
        .as_ref()
        .ok_or(Error::InvalidResponse)?
        .phase;
    let advanced = match phase {
        Phase::Accepted | Phase::Permission => matches!(
            next,
            Phase::Permission | Phase::Enqueueing | Phase::Downloading | Phase::Failed
        ),
        Phase::Enqueueing => matches!(next, Phase::Downloading | Phase::Downloaded | Phase::Failed),
        Phase::Downloading => matches!(next, Phase::Downloaded | Phase::Failed),
        Phase::Downloaded => next == Phase::Verifying,
        Phase::Verifying => matches!(next, Phase::Ready | Phase::Failed),
        Phase::CancellingDownload => next == Phase::Cancelled,
        _ => false,
    };
    if next == phase || advanced {
        Ok(())
    } else {
        Err(Error::InvalidResponse)
    }
}
