//! Actual discovery request counts and acknowledged outcomes, without remote payloads.

use super::super::{check::Status, error::Error, http::Client};
use std::time::{Duration, Instant};

/// One completed root-owned check; no URLs, release text or library identities.
#[derive(serde::Serialize)]
pub struct Discovery {
    status: Option<Status>,
    error: Option<Error>,
    requests: u8,
    body_bytes: u64,
    duration_us: u128,
    deadline_exceeded: Option<bool>,
    revision: Option<u64>,
}

/// Route an explicit diagnostic command through the ordinary shared admission owner.
///
/// This is available only in `perf_metrics` builds. It accepts no URL, credentials,
/// candidate or install command. Admission failure records a bounded result; the
/// worker records the actual HTTP/persistence outcome, not the browser event time.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn request() {
    let started = Instant::now();
    if let Err(error) = super::super::coordinator::manual() {
        record(&Err(error), None, started.elapsed());
    }
}

/// Record actual transport counts and the result after acknowledged persistence.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(in crate::app_update) fn record(
    result: &Result<(u64, Status), Error>,
    client: Option<&Client>,
    elapsed: Duration,
) {
    let details = Discovery {
        status: result.as_ref().ok().map(|(_, status)| *status),
        error: result.as_ref().err().copied(),
        requests: client.map_or(0, |client| client.requests),
        body_bytes: client.map_or(0, |client| client.body_bytes),
        duration_us: elapsed.as_micros(),
        deadline_exceeded: client.map(|client| Instant::now() >= client.deadline),
        revision: result.as_ref().ok().map(|(revision, _)| *revision),
    };
    crate::perf_metrics::record(crate::perf_metrics::Event::AppUpdateDiscovery { details });
}
