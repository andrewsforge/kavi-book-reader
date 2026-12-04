//! Bounded terminal native outcomes, never raw installer or exception messages.

use super::{super::error::Error, phase::Phase};

/// A native acknowledgement retained until confirmed owned cleanup retires it.
#[derive(Clone, Debug, Eq, PartialEq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::app_update) struct Receipt {
    /// Closed-set result code produced by the native owner.
    pub outcome: String,
    /// Actual native wall-clock receipt time; not a monotonic timer.
    pub at_ms: u64,
}

impl Receipt {
    /// Check that the bounded receipt agrees with its native terminal phase.
    ///
    /// # Errors
    /// Rejects unknown outcomes, incompatible phases and unrepresentable wall times.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(in crate::app_update) fn validate(&self, phase: Phase) -> Result<(), Error> {
        let allowed = match phase {
            Phase::Installed => matches!(self.outcome.as_str(), "installed" | "already_installed"),
            Phase::Cancelled => self.outcome == "cancelled",
            Phase::Failed => matches!(
                self.outcome.as_str(),
                "permission_denied"
                    | "download_failed"
                    | "download_space"
                    | "download_missing"
                    | "download_size"
                    | "download_obsolete"
                    | "verification_failed"
                    | "verification_source"
                    | "verification_size"
                    | "verification_digest"
                    | "verification_package"
                    | "verification_version"
                    | "verification_obsolete"
                    | "verification_sdk"
                    | "verification_abi"
                    | "verification_signer"
                    | "verification_storage"
                    | "checkpoint_failed"
                    | "install_failed"
                    | "install_blocked"
                    | "install_space"
                    | "install_incompatible"
                    | "install_conflict"
                    | "install_interrupted"
                    | "storage_failed"
            ),
            _ => false,
        };
        if !allowed || self.at_ms > 0x7fff_ffff_ffff_ffff {
            return Err(Error::CorruptState);
        }
        Ok(())
    }
}
