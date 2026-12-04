//! Read-only native journal snapshots; Rust never serializes or rewrites OS job state.

pub(super) mod operation;
pub(super) mod phase;
mod receipt;

use super::error::Error;
use operation::Operation;

/// Validated snapshot of the native owner's durable transaction record.
#[derive(Clone, Debug, Eq, PartialEq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Journal {
    /// Exact supported native schema.
    pub schema: u32,
    /// Native compare-and-commit revision.
    pub revision: u64,
    /// Monotonic native operation generation, retained after retirement.
    pub generation: u64,
    /// The one native-owned operation, if any.
    #[serde(deserialize_with = "super::state::required_option")]
    pub operation: Option<Operation>,
}

#[derive(serde::Deserialize)]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
enum Reply {
    Ok { journal: Box<Journal> },
    Error { code: Error },
}

impl Journal {
    /// Decode a bounded native envelope; absence and failure are distinct results.
    ///
    /// # Errors
    /// Returns native storage failures or rejects malformed/unbounded snapshots.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(super) fn decode(payload: &str) -> Result<Self, Error> {
        if payload.is_empty() || payload.len() > 9216 {
            return Err(Error::InvalidResponse);
        }
        match serde_json::from_str(payload).map_err(|_| Error::InvalidResponse)? {
            Reply::Ok { journal } => {
                journal.validate()?;
                Ok(*journal)
            }
            Reply::Error { code } => Err(code),
        }
    }

    /// Validate a snapshot before exposing native recovery state to the coordinator.
    ///
    /// # Errors
    /// Rejects unsupported schemas and invalid revisions or operation identities.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(super) fn validate(&self) -> Result<(), Error> {
        if self.schema != 1 {
            return Err(Error::StateSchema);
        }
        if self.revision > 0x7fff_ffff_ffff_ffff || self.generation > self.revision {
            return Err(Error::CorruptState);
        }
        if let Some(operation) = &self.operation {
            operation.validate(self.generation)?;
        }
        if self.generation == 0 {
            if self.revision != 0 {
                return Err(Error::CorruptState);
            }
        } else {
            // Every earlier generation needed accept, a terminal receipt and retire.
            let writes = match &self.operation {
                None => 3,
                Some(operation) if operation.phase.terminal() => 2,
                Some(_) => 1,
            };
            let minimum = (self.generation - 1)
                .checked_mul(3)
                .and_then(|value| value.checked_add(writes))
                .ok_or(Error::CorruptState)?;
            if self.revision < minimum {
                return Err(Error::CorruptState);
            }
        }
        Ok(())
    }

    /// Whether a nonterminal native operation still owns update work.
    #[cfg(feature = "perf_metrics")]
    #[must_use]
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(super) fn active(&self) -> bool {
        self.operation
            .as_ref()
            .is_some_and(|value| !value.phase.terminal())
    }
}
