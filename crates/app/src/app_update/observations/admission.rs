//! Actual coordinator decisions and persisted windows, without release notes or book data.

use super::super::{check::Status, coordinator::view::View, error::Error, state::State};

/// One admission transition observed inside the root coordinator.
#[derive(serde::Serialize)]
pub struct Admission {
    phase: &'static str,
    busy: bool,
    manual: bool,
    recent: bool,
    status: Option<Status>,
    error: Option<Error>,
    command_error: Option<Error>,
    revision: Option<u64>,
    next_anchor_ms: Option<u64>,
    next_delay_ms: Option<u64>,
    failures: Option<u8>,
    offered_version: Option<u64>,
}

/// Record a real decision; this is not a browser-provided status or clock.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(in crate::app_update) fn record(phase: &'static str, view: &View, state: Option<&State>) {
    let details = Admission {
        phase,
        busy: view.busy,
        manual: view.manual,
        recent: view.recent,
        status: view.result.and_then(Result::ok),
        error: view.result.and_then(Result::err),
        command_error: view.command_error,
        revision: state.map(|state| state.revision),
        next_anchor_ms: state
            .and_then(|state| state.next_check.as_ref())
            .map(|window| window.anchor_ms),
        next_delay_ms: state
            .and_then(|state| state.next_check.as_ref())
            .map(|window| window.delay_ms),
        failures: state.map(|state| state.failures),
        offered_version: view
            .offer
            .as_ref()
            .map(|cache| cache.candidate.version_code),
    };
    crate::perf_metrics::record(crate::perf_metrics::Event::AppUpdateAdmission { details });
}
