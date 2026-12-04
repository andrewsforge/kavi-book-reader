//! Typed download observations, separate from the durable native transaction.

use super::{
    error::Error,
    journal::{phase::Phase, Journal},
};

/// The latest bounded sample from the owned `DownloadManager` row.
#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Progress {
    /// A reported manager status, not a guessed network state.
    pub state: State,
    /// Actual transferred bytes only when the manager confirmed the expected extent.
    #[serde(deserialize_with = "super::state::required_option")]
    pub bytes: Option<u64>,
}

/// A nonterminal system transfer state.
#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Deserialize)]
#[cfg_attr(feature = "perf_metrics", derive(serde::Serialize))]
#[serde(rename_all = "snake_case")]
pub(super) enum State {
    /// The system has queued the job.
    Queued,
    /// The system reports an active transfer.
    Running,
    /// The system is waiting for network connectivity.
    Network,
    /// The system is holding the job for an unmetered connection.
    Unmetered,
    /// The system reports a scheduled retry, without an ETA.
    Retry,
    /// The system paused the job without a supported explanation.
    Paused,
}

/// An acknowledged native snapshot and an optional volatile progress sample.
pub(super) struct Report {
    /// The only authoritative consent and OS identifiers.
    pub journal: Journal,
    /// Only the currently bound downloading operation may have a sample.
    pub progress: Option<Progress>,
    /// Whether this reply observed the bound OS row rather than only refreshing the journal.
    pub checked_row: bool,
}

#[derive(serde::Deserialize)]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
enum Reply {
    Ok {
        journal: Box<Journal>,
        #[serde(deserialize_with = "super::state::required_option")]
        progress: Option<Progress>,
        checked_row: bool,
    },
    Error {
        code: Error,
    },
}

impl Report {
    /// Decode one bounded native response before projecting download progress.
    ///
    /// # Errors
    /// Rejects inconsistent job/sample binding or an unrepresentable payload.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(super) fn decode(payload: &str) -> Result<Self, Error> {
        if payload.is_empty() || payload.len() > 9216 {
            return Err(Error::InvalidResponse);
        }
        match serde_json::from_str(payload).map_err(|_| Error::InvalidResponse)? {
            Reply::Ok {
                journal,
                progress,
                checked_row,
            } => {
                journal.validate()?;
                if progress.is_some_and(|sample| {
                    !checked_row
                        || journal.operation.as_ref().is_none_or(|operation| {
                            operation.phase != Phase::Downloading
                                || sample.bytes.is_some_and(|bytes| {
                                    bytes > operation.candidate.size
                                        || sample.state == State::Queued
                                })
                        })
                }) {
                    return Err(Error::InvalidResponse);
                }
                Ok(Self {
                    journal: *journal,
                    progress,
                    checked_row,
                })
            }
            Reply::Error { code } => Err(code),
        }
    }
}
