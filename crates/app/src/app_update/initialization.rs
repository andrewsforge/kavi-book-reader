//! Ordered native initialization with independent typed identity and journal results.

use super::{error::Error, identity::InstalledIdentity, journal::Journal};

/// Maximum outer envelope size before allocating either bounded native response.
pub(super) const MAX_RESPONSE_BYTES: usize = 32_768;

/// Retained native facts; a journal failure never masquerades as an empty operation.
#[derive(Clone, Debug)]
pub(super) struct Initialization {
    /// Actual installed identity, independent of the journal's storage health.
    pub identity: Result<InstalledIdentity, Error>,
    /// Read-only native transaction snapshot or its explicit persistence failure.
    pub journal: Result<Journal, Error>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Reply {
    identity: String,
    journal: String,
}

impl Initialization {
    /// Decode both responses from one ordered worker admission.
    ///
    /// # Errors
    /// Rejects a malformed outer envelope; individual failures remain typed fields.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(super) fn decode(payload: &str) -> Result<Self, Error> {
        if payload.is_empty() || payload.len() > MAX_RESPONSE_BYTES {
            return Err(Error::InvalidResponse);
        }
        let reply: Reply = serde_json::from_str(payload).map_err(|_| Error::InvalidResponse)?;
        Ok(Self {
            identity: InstalledIdentity::decode(&reply.identity),
            journal: Journal::decode(&reply.journal),
        })
    }
}
