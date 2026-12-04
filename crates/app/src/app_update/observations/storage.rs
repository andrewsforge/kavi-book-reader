//! Bounded storage acknowledgements, distinct from root caller outcomes.

use super::super::{
    checkpoint::Error as CheckpointError,
    continuation::Permission,
    download::{Report, State as DownloadState},
    error::Error,
    journal::{phase::Phase as NativePhase, Journal},
    state::State,
};
use std::time::Duration;

/// Storage facts only: no candidate payload, operation identifier or private paths.
#[derive(serde::Serialize)]
#[serde(transparent)]
pub struct Storage(Phase);

#[derive(serde::Serialize)]
#[serde(tag = "phase", rename_all = "snake_case")]
enum Phase {
    /// Actual disk-worker acknowledgement, possibly after its caller timed out.
    Loaded {
        created: bool,
        rebased: bool,
        revision: u64,
        next_delay_ms: u64,
    },
    /// Result delivered to the retained check resource, not a native job event.
    Checks {
        revision: Option<u64>,
        has_cache: bool,
        has_etag: bool,
        has_deferral: bool,
        error: Option<Error>,
    },
    /// Result delivered to the retained native resource after journal validation.
    Native {
        revision: Option<u64>,
        generation: Option<u64>,
        has_operation: bool,
        active: bool,
        has_receipt: bool,
        operation_phase: Option<NativePhase>,
        has_download: bool,
        has_session: bool,
        platform_success_reported: bool,
        outcome: Option<String>,
        error: Option<Error>,
    },
    /// A live notification sample or a request to show the optional permission prompt.
    Continuation {
        prompt_requested: bool,
        permission: Option<Permission>,
        reopened: bool,
        error: Option<Error>,
    },
    /// Acknowledgement of an explicit source settings request, not platform trust.
    SourceSettings {
        revision: Option<u64>,
        generation: Option<u64>,
        error: Option<Error>,
    },
    /// A native download caller outcome, including its bounded progress sample.
    Download {
        requested_phase: NativePhase,
        operation_phase: Option<NativePhase>,
        revision: Option<u64>,
        generation: Option<u64>,
        has_download: bool,
        checked_row: bool,
        transfer: Option<DownloadState>,
        bytes: Option<u64>,
        duration_us: u128,
        error: Option<Error>,
    },
    /// Acknowledged APK preparation stage, without paths or signature bytes.
    Verification {
        requested_phase: NativePhase,
        operation_phase: Option<NativePhase>,
        revision: Option<u64>,
        verified_bytes: Option<u64>,
        outcome: Option<String>,
        duration_us: u128,
        error: Option<Error>,
    },
    /// Foreground observation of a real installer boundary, not a synthesized outcome.
    Installer {
        step: &'static str,
        operation_phase: Option<NativePhase>,
        revision: Option<u64>,
        has_session: bool,
        staged_bytes: Option<u64>,
        outcome: Option<String>,
        duration_us: u128,
        error: Option<Error>,
    },
    /// Acknowledged reading/settings checkpoint, not a native commit claim.
    Checkpoint {
        mode: Option<&'static str>,
        duration_us: u128,
        error: Option<CheckpointError>,
    },
}

/// Record only observed installer acknowledgements without a session ID or package path.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(in crate::app_update) fn installer(
    step: &'static str,
    result: &Result<Journal, Error>,
    duration: Duration,
) {
    let journal = result.as_ref().ok();
    let operation = journal.and_then(|value| value.operation.as_ref());
    crate::perf_metrics::record(crate::perf_metrics::Event::AppUpdateStorage {
        details: Storage(Phase::Installer {
            step,
            operation_phase: operation.map(|value| value.phase),
            revision: journal.map(|value| value.revision),
            has_session: operation.is_some_and(|value| value.session_id.is_some()),
            staged_bytes: operation
                .filter(|value| step == "stage" && value.phase == NativePhase::Checkpointing)
                .map(|value| value.candidate.size),
            outcome: operation
                .and_then(|value| value.receipt.as_ref())
                .map(|value| value.outcome.clone()),
            duration_us: duration.as_micros(),
            error: result.as_ref().err().copied(),
        }),
    });
}

/// Record a checkpoint acknowledgement without the reader identity or locators.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(in crate::app_update) fn checkpoint(
    mode: Option<&'static str>,
    error: Option<CheckpointError>,
    duration: Duration,
) {
    crate::perf_metrics::record(crate::perf_metrics::Event::AppUpdateStorage {
        details: Storage(Phase::Checkpoint {
            mode,
            duration_us: duration.as_micros(),
            error,
        }),
    });
}

/// Record the actually acknowledged disk state and bounded rollback repair.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(in crate::app_update) fn loaded(state: &State, created: bool, rebased: bool, now_ms: u64) {
    crate::perf_metrics::record(crate::perf_metrics::Event::AppUpdateStorage {
        details: Storage(Phase::Loaded {
            created,
            rebased,
            revision: state.revision,
            next_delay_ms: state.automatic_delay_ms(now_ms),
        }),
    });
}

/// Record the check caller's outcome, including a bounded timeout or refusal.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(in crate::app_update) fn checks(result: &Result<State, Error>) {
    let state = result.as_ref().ok();
    crate::perf_metrics::record(crate::perf_metrics::Event::AppUpdateStorage {
        details: Storage(Phase::Checks {
            revision: state.map(|value| value.revision),
            has_cache: state.is_some_and(|value| value.cache.is_some()),
            has_etag: state.is_some_and(|value| {
                value
                    .cache
                    .as_ref()
                    .is_some_and(|cache| cache.etag.is_some())
            }),
            has_deferral: state.is_some_and(|value| value.deferred.is_some()),
            error: result.as_ref().err().copied(),
        }),
    });
}

/// Record the native caller's outcome without exposing consent or asset payloads.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(in crate::app_update) fn native(result: &Result<Journal, Error>) {
    let journal = result.as_ref().ok();
    let operation = journal.and_then(|value| value.operation.as_ref());
    crate::perf_metrics::record(crate::perf_metrics::Event::AppUpdateStorage {
        details: Storage(Phase::Native {
            revision: journal.map(|value| value.revision),
            generation: journal.map(|value| value.generation),
            has_operation: operation.is_some(),
            active: journal.is_some_and(Journal::active),
            has_receipt: operation.is_some_and(|value| value.receipt.is_some()),
            operation_phase: operation.map(|value| value.phase),
            has_download: operation.is_some_and(|value| value.download_id.is_some()),
            has_session: operation.is_some_and(|value| value.session_id.is_some()),
            platform_success_reported: operation
                .is_some_and(|value| value.install_success_reported),
            outcome: operation
                .and_then(|value| value.receipt.as_ref())
                .map(|value| value.outcome.clone()),
            error: result.as_ref().err().copied(),
        }),
    });
}

/// Record only foreground notification observations, not the text, intent or operation identity.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(in crate::app_update) fn continuation(
    prompt_requested: bool,
    permission: Option<Permission>,
    reopened: bool,
    error: Option<Error>,
) {
    crate::perf_metrics::record(crate::perf_metrics::Event::AppUpdateStorage {
        details: Storage(Phase::Continuation {
            prompt_requested,
            permission,
            reopened,
            error,
        }),
    });
}

/// Record the journal-qualified launch request, not the Settings result or permission.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(in crate::app_update) fn source_settings(result: &Result<Journal, Error>) {
    let journal = result.as_ref().ok();
    crate::perf_metrics::record(crate::perf_metrics::Event::AppUpdateStorage {
        details: Storage(Phase::SourceSettings {
            revision: journal.map(|value| value.revision),
            generation: journal.map(|value| value.generation),
            error: result.as_ref().err().copied(),
        }),
    });
}

/// Record one foreground native call, not the count or duration of system transfers.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(in crate::app_update) fn download(
    phase: NativePhase,
    result: &Result<Report, Error>,
    duration: Duration,
) {
    let report = result.as_ref().ok();
    let operation = report.and_then(|sample| sample.journal.operation.as_ref());
    let progress = report.and_then(|sample| sample.progress);
    crate::perf_metrics::record(crate::perf_metrics::Event::AppUpdateStorage {
        details: Storage(Phase::Download {
            requested_phase: phase,
            operation_phase: operation.map(|value| value.phase),
            revision: report.map(|value| value.journal.revision),
            generation: report.map(|value| value.journal.generation),
            has_download: operation.is_some_and(|value| value.download_id.is_some()),
            checked_row: report.is_some_and(|value| value.checked_row),
            transfer: progress.map(|value| value.state),
            bytes: progress.and_then(|value| value.bytes),
            duration_us: duration.as_micros(),
            error: result.as_ref().err().copied(),
        }),
    });
}

/// Record the acknowledged private preparation stage, not an installer result.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(in crate::app_update) fn verification(
    phase: NativePhase,
    result: &Result<Report, Error>,
    duration: Duration,
) {
    let report = result.as_ref().ok();
    let operation = report.and_then(|sample| sample.journal.operation.as_ref());
    crate::perf_metrics::record(crate::perf_metrics::Event::AppUpdateStorage {
        details: Storage(Phase::Verification {
            requested_phase: phase,
            operation_phase: operation.map(|value| value.phase),
            revision: report.map(|value| value.journal.revision),
            verified_bytes: operation
                .filter(|value| value.phase == NativePhase::Ready)
                .map(|value| value.candidate.size),
            outcome: operation
                .and_then(|value| value.receipt.as_ref())
                .map(|value| value.outcome.clone()),
            duration_us: duration.as_micros(),
            error: result.as_ref().err().copied(),
        }),
    });
}
