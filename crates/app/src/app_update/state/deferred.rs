//! A version-specific automatic-offer deferral, independent of reading settings.

use super::{super::error::Error, candidate::version_code, window::Window};

/// One Later decision for a stable release and its bounded time window.
#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::app_update) struct Deferred {
    /// Release tag whose automatic offer is deferred.
    pub tag: String,
    /// The actual deferral window; explicit manual checks may bypass the offer guard.
    pub window: Window,
}

impl Deferred {
    /// Validate the release identity and time window before persisting a decision.
    ///
    /// # Errors
    /// Rejects malformed tags and invalid timestamp windows.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(in crate::app_update) fn validate(&self) -> Result<(), Error> {
        version_code(&self.tag)?;
        self.window.validate()
    }
}
