//! Immutable native operation identity and phase-qualified Android job references.

use super::{
    super::{continuation::Notice, error::Error, state::candidate::Candidate},
    phase::Phase,
    receipt::Receipt,
};

/// One accepted native operation; no Rust mutation/serialization API is provided.
#[derive(Clone, Debug, Eq, PartialEq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::app_update) struct Operation {
    /// Native-generated anonymous identifier.
    pub id: String,
    /// Native generation bound to this exact operation.
    pub generation: u64,
    /// Captured immutable release/asset identity.
    pub candidate: Candidate,
    /// Explicit consent recorded by the native accept operation.
    pub consent: bool,
    /// Wall-clock consent time, not an instruction to start work on recovery.
    pub consent_at_ms: u64,
    /// Authoritative native phase.
    pub phase: Phase,
    /// Actual `DownloadManager` ID, never a caller-invented placeholder.
    #[serde(deserialize_with = "crate::app_update::state::required_option")]
    pub download_id: Option<u64>,
    /// Actual `PackageInstaller` session ID, if one has been acknowledged.
    #[serde(deserialize_with = "crate::app_update::state::required_option")]
    pub session_id: Option<u32>,
    /// Matching terminal receipt, if and only if the phase is terminal.
    #[serde(deserialize_with = "crate::app_update::state::required_option")]
    pub receipt: Option<Receipt>,
    /// A native boot count retained only across a possibly unacknowledged enqueue.
    #[serde(default)]
    pub enqueue_boot_count: Option<u32>,
    /// The boot in which a session creation or possible commit was admitted.
    #[serde(default)]
    pub session_boot_count: Option<u32>,
    /// A genuine success status retained independently of the current installed facts.
    #[serde(default)]
    pub install_success_reported: bool,
    /// Locale text captured with this consent for optional platform notices.
    #[serde(default)]
    pub notice: Option<Notice>,
}

impl Operation {
    /// Validate operation binding and phase-specific references without replaying anything.
    ///
    /// # Errors
    /// Rejects stale/malformed identities, candidate mismatches and invalid job phases.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(in crate::app_update) fn validate(&self, generation: u64) -> Result<(), Error> {
        if self.id.len() != 32
            || !self
                .id
                .bytes()
                .all(|value| value.is_ascii_digit() || (b'a'..=b'f').contains(&value))
            || self.generation == 0
            || self.generation != generation
            || !self.consent
            || self.consent_at_ms > 0x7fff_ffff_ffff_ffff
            || self
                .download_id
                .is_some_and(|value| value == 0 || value > 0x7fff_ffff_ffff_ffff)
            || self
                .session_id
                .is_some_and(|value| value == 0 || value > 0x7fff_ffff)
            || self
                .enqueue_boot_count
                .is_some_and(|value| value > 0x7fff_ffff || self.phase != Phase::Enqueueing)
            || self.session_boot_count.is_some_and(|value| {
                value > 0x7fff_ffff
                    || (self.phase != Phase::CreatingSession && !self.phase.commit_pending())
            })
            || (self.install_success_reported
                && self.phase != Phase::Unknown
                && self
                    .receipt
                    .as_ref()
                    .is_none_or(|receipt| receipt.outcome != "already_installed"))
            || self.notice.as_ref().is_some_and(|notice| !notice.valid())
            || self.phase.terminal() != self.receipt.is_some()
        {
            return Err(Error::CorruptState);
        }
        self.candidate.validate().map_err(|_| Error::CorruptState)?;
        let identifiers_match = match self.phase {
            Phase::Accepted | Phase::Permission | Phase::Enqueueing => {
                self.download_id.is_none() && self.session_id.is_none()
            }
            Phase::Downloading
            | Phase::Downloaded
            | Phase::CancellingDownload
            | Phase::Verifying
            | Phase::Ready
            | Phase::CreatingSession => self.download_id.is_some() && self.session_id.is_none(),
            Phase::Staging
            | Phase::Checkpointing
            | Phase::Committing
            | Phase::Confirmation
            | Phase::Unknown => self.download_id.is_some() && self.session_id.is_some(),
            Phase::Installed | Phase::Cancelled | Phase::Failed => true,
        };
        if !identifiers_match
            || (self.install_success_reported
                && (self.download_id.is_none() || self.session_id.is_none()))
        {
            return Err(Error::CorruptState);
        }
        if let Some(receipt) = &self.receipt {
            receipt.validate(self.phase)?;
            if receipt.outcome == "installed"
                && (self.download_id.is_none() || self.session_id.is_none())
            {
                return Err(Error::CorruptState);
            }
        }
        Ok(())
    }
}
