//! Network timeout and retry primitives for the SMB backend.

use std::fmt::Display;
use std::future::Future;
use std::time::Duration;

use smb::{Client, UncPath};

use super::SmbLocation;
use crate::library::creds::SmbCreds;

/// Timeout for every SMB network operation.
pub(super) const NET_TIMEOUT: Duration = Duration::from_secs(10);

/// Give up the scan after this many CONSECUTIVE reconnects that made no progress
/// (each successful item/walk resets the counter). Guards against a flapping
/// network where reconnect keeps succeeding but the next op keeps timing out —
/// otherwise the spinner could spin forever despite the per-break retry cap.
pub(super) const MAX_STALLS: u32 = 5;

const CLOSE_TIMEOUT: Duration = Duration::from_secs(5);
const RECONNECT_DELAYS: [Duration; 5] = [
    Duration::from_secs(1),
    Duration::from_secs(2),
    Duration::from_secs(4),
    Duration::from_secs(8),
    Duration::from_secs(16),
];

/// Typed SMB network error used before mapping to user-facing strings.
#[derive(Clone, Debug)]
pub(super) enum SmbNetError {
    /// Timeout or dropped connection. This error is retryable.
    ConnLost(String),
    /// A real operation error. This is not retried by scan resume logic.
    Other(String),
}

impl SmbNetError {
    pub(super) fn into_string(self) -> String {
        match self {
            Self::ConnLost(msg) | Self::Other(msg) => msg,
        }
    }
}

fn classify_error<E: Display>(error: E) -> SmbNetError {
    let msg = error.to_string();
    let lower = msg.to_ascii_lowercase();
    if lower.contains("timed out")
        || lower.contains("timeout")
        || lower.contains("connection reset")
        || lower.contains("connection aborted")
        || lower.contains("broken pipe")
        || lower.contains("not connected")
        || lower.contains("disconnected")
        || lower.contains("transport endpoint")
        || lower.contains("network is unreachable")
        || lower.contains("host is down")
    {
        SmbNetError::ConnLost(msg)
    } else {
        SmbNetError::Other(msg)
    }
}

/// Await one SMB operation with the shared network timeout.
pub(super) async fn net_await<T, E, F>(op: F) -> Result<T, SmbNetError>
where
    E: Display,
    F: Future<Output = Result<T, E>>,
{
    match tokio::time::timeout(NET_TIMEOUT, op).await {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(error)) => Err(classify_error(error)),
        Err(_) => Err(SmbNetError::ConnLost("timeout".to_owned())),
    }
}

/// Preserve native result types under the same deadline for keyed delete-status handling.
/// The returned timeout retains the caller's future and its borrowing lifetime.
///
/// # Panics
/// Requires a Tokio runtime with its time driver enabled.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) fn net_deadline<F: Future>(op: F) -> tokio::time::Timeout<F> {
    tokio::time::timeout(NET_TIMEOUT, op)
}

/// Await one SMB directory stream step with the shared network timeout.
pub(super) async fn net_next<T, E, F>(op: F) -> Result<Option<T>, SmbNetError>
where
    E: Display,
    F: Future<Output = Option<Result<T, E>>>,
{
    match tokio::time::timeout(NET_TIMEOUT, op).await {
        Ok(Some(Ok(value))) => Ok(Some(value)),
        Ok(Some(Err(error))) => Err(classify_error(error)),
        Ok(None) => Ok(None),
        Err(_) => Err(SmbNetError::ConnLost("timeout".to_owned())),
    }
}

/// Close a dead SMB resource without blocking recovery.
pub(super) async fn close_await<T, E, F>(op: F)
where
    F: Future<Output = Result<T, E>>,
{
    let _ = tokio::time::timeout(CLOSE_TIMEOUT, op).await;
}

/// Reconnect to the same SMB location with bounded exponential backoff.
pub(super) async fn reconnect_backoff(
    loc: &SmbLocation,
    creds: &SmbCreds,
) -> Result<(Client, UncPath), SmbNetError> {
    let mut last = "connection lost".to_owned();
    for (idx, delay) in RECONNECT_DELAYS.iter().enumerate() {
        #[cfg(all(debug_assertions, feature = "trace_logs"))]
        tracing::warn!(
            target: "smb",
            delay_ms = delay.as_millis(),
            "smb reconnect attempt"
        );
        match Box::pin(super::net::connect(loc, creds)).await {
            Ok(pair) => return Ok(pair),
            Err(SmbNetError::ConnLost(msg)) => {
                last = msg;
                if idx + 1 == RECONNECT_DELAYS.len() {
                    break;
                }
                tokio::time::sleep(*delay).await;
            }
            Err(error @ SmbNetError::Other(_)) => return Err(error),
        }
    }
    #[cfg(all(debug_assertions, feature = "trace_logs"))]
    tracing::warn!(target: "smb", error = %last, "smb reconnect gave up");
    Err(SmbNetError::ConnLost(last))
}

/// Replace a dead client after a successful reconnect.
pub(super) async fn replace_with_reconnect(
    client: &mut Client,
    unc: &mut UncPath,
    loc: &SmbLocation,
    creds: &SmbCreds,
) -> Result<(), SmbNetError> {
    let (new_client, new_unc) = Box::pin(reconnect_backoff(loc, creds)).await?;
    let old = std::mem::replace(client, new_client);
    close_await(old.close()).await;
    *unc = new_unc;
    Ok(())
}
