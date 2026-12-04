//! Native transaction phases, including uncertain side-effect admission boundaries.

/// One native-owned phase; parsing a phase does not authorize replaying its work.
#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Deserialize)]
#[cfg_attr(feature = "perf_metrics", derive(serde::Serialize))]
#[serde(rename_all = "snake_case")]
pub(in crate::app_update) enum Phase {
    /// Explicit consent has been durably accepted.
    Accepted,
    /// The same operation awaits the Android source permission.
    Permission,
    /// Download admission intent exists; an interruption requires reconciliation.
    Enqueueing,
    /// A real `DownloadManager` job owns the transfer.
    Downloading,
    /// The system transfer finished with the agreed extent; the bytes are not verified.
    Downloaded,
    /// Durable cancellation intent for the owned system transfer.
    CancellingDownload,
    /// Completed download bytes are being verified.
    Verifying,
    /// Verified private bytes await explicit continuation.
    Ready,
    /// Session creation intent exists; do not blindly create another session.
    CreatingSession,
    /// A real `PackageInstaller` session is receiving verified bytes.
    Staging,
    /// The current reading state must be durably acknowledged before commit.
    Checkpointing,
    /// Session commit was admitted; cancellation is no longer assumed safe.
    Committing,
    /// Android requires foreground user confirmation.
    Confirmation,
    /// The existing installer session outcome must be reconciled.
    Unknown,
    /// A terminal installed receipt has been stored.
    Installed,
    /// A terminal cancellation receipt has been stored.
    Cancelled,
    /// A terminal bounded failure receipt has been stored.
    Failed,
}

impl Phase {
    ebook_engine::traceable_const! {
        /// A terminal phase requires a matching native receipt, not merely absent OS work.
        #[must_use]
        #[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument(skip_all))]
        pub(in crate::app_update) fn terminal(self) -> bool {
            matches!(self, Self::Installed | Self::Cancelled | Self::Failed)
        }
    }

    ebook_engine::traceable_const! {
        /// Explicit cancellation is allowed before any installer work begins.
        #[must_use]
        #[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument(skip_all))]
        pub(in crate::app_update) fn can_cancel(self) -> bool {
            matches!(self, Self::Accepted | Self::Permission | Self::Downloading | Self::Downloaded | Self::Verifying | Self::Ready)
        }
    }

    ebook_engine::traceable_const! {
        /// The installer owns these phases, including an outcome not yet acknowledged.
        #[must_use]
        #[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument(skip_all))]
        pub(in crate::app_update) fn install_pending(self) -> bool {
            matches!(self, Self::CreatingSession | Self::Staging | Self::Checkpointing) || self.commit_pending()
        }
    }

    ebook_engine::traceable_const! {
        /// Android may still replace the running process; do not admit reader mutations.
        #[must_use]
        #[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument(skip_all))]
        pub(in crate::app_update) fn commit_pending(self) -> bool {
            matches!(self, Self::Committing | Self::Confirmation | Self::Unknown)
        }
    }
}
