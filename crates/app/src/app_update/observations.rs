//! Opt-in observation of the outcome delivered to the retained root identity resource.

pub mod admission;
pub mod discovery;
pub mod storage;

use super::{error::Error, identity::InstalledIdentity};

/// Public build facts and the bounded outcome observed by the root identity resource.
#[derive(serde::Serialize)]
pub struct Identity {
    outcome: &'static str,
    version_code: Option<u64>,
    runtime_sdk: Option<u32>,
    min_sdk: Option<u32>,
    target_sdk: Option<u32>,
    signer_count: usize,
    matches_release_signer: bool,
    error: Option<Error>,
}

/// Record the root caller's result, including refusal; never dump native metadata.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) fn record(result: &Result<InstalledIdentity, Error>) {
    let value = result.as_ref().ok();
    let details = Identity {
        outcome: if result.is_ok() { "accepted" } else { "failed" },
        version_code: value.map(|value| value.version_code),
        runtime_sdk: value.map(|value| value.runtime_sdk),
        min_sdk: value.map(|value| value.min_sdk),
        target_sdk: value.map(|value| value.target_sdk),
        signer_count: value.map_or(0, |value| value.signers.len()),
        matches_release_signer: value.is_some_and(InstalledIdentity::release_signed),
        error: result.as_ref().err().copied(),
    };
    crate::perf_metrics::record(crate::perf_metrics::Event::AppIdentity { details });
}
