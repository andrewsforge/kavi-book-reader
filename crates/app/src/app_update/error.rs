//! Bounded failures of application-owned Android updates and their storage.

/// An updater failure without native exception text or private platform data.
#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Deserialize)]
#[cfg_attr(feature = "perf_metrics", derive(serde::Serialize))]
#[serde(rename_all = "snake_case")]
pub(super) enum Error {
    /// Another root-owned query still holds the single worker slot.
    Busy,
    /// Bootstrap or the foreground window is not ready to admit network work.
    #[serde(skip_deserializing)]
    NotReady,
    /// A persisted anti-repeat window is active but no local result survived restart.
    #[serde(skip_deserializing)]
    RepeatLimited,
    /// The initiating scope no longer owns this result.
    Cancelled,
    /// The caller stopped waiting; an already running native call is still owned.
    Timeout,
    /// The native context, class loader or result channel is unavailable.
    Bridge,
    /// The owned blocking worker failed to finish normally.
    Worker,
    /// The bounded response does not match the typed protocol.
    InvalidResponse,
    /// The received package identity violates its domain limits.
    InvalidIdentity,
    /// Android could not resolve the application's own package.
    PackageUnavailable,
    /// Android did not provide a usable current signing certificate set.
    SigningUnavailable,
    /// Package inspection was incorrectly requested on the Android main thread.
    WrongThread,
    /// Android rejected the package query for another bounded native reason.
    NativeFailure,
    /// The updater's own storage could not be opened, read or committed.
    Storage,
    /// A persisted updater record is malformed or exceeds its bounds.
    CorruptState,
    /// The stored schema is not supported by this application version.
    StateSchema,
    /// The caller's revision or operation identity is no longer current.
    Conflict,
    /// A system job or its destination did not match the owned consent.
    DownloadMismatch,
    /// The supported, app-specific Android source settings screen could not be opened.
    SourceSettingsUnavailable,
    /// Android may still be opening its settings screen after the bounded caller wait.
    SourceSettingsUnconfirmed,
    /// Android could not report the current source trust before any enqueue.
    SourceCheckUnavailable,
    /// The reading or settings proof could not authorize a new commit.
    CheckpointRejected,
    /// The reader lost focus or the short native admission boundary expired.
    InstallForeground,
    /// Android no longer trusts this source for installing packages.
    InstallSourceBlocked,
    /// The exact owned session cannot be confirmed or has not yet retired.
    InstallSessionUnavailable,
    /// The sealed artifact changed after staging; no commit is authorized.
    InstallArtifactChanged,
    /// The system confirmation is not available in this reader process.
    InstallConfirmationUnavailable,
    /// The system may still be opening its confirmation from the last request.
    InstallConfirmationUnconfirmed,
    /// This reader window cannot sample or request optional notification access.
    NotificationUnavailable,
    /// An updater state or command violates its domain contract.
    InvalidState,
    /// A failed persistence acknowledgement fences this process from further work.
    PersistenceUncertain,
    /// Anonymous release transport failed without exposing a URL or response body.
    Network,
    /// Release metadata, checksum or expected artifact identity is invalid.
    InvalidRelease,
    /// The published release is older than the actual installed package.
    StaleRelease,
    /// An HTTP response exceeded the metadata or checksum byte limit.
    ResponseTooLarge,
    /// A redirect left the fixed release source or its permitted artifact hosts.
    RedirectRejected,
}

impl std::fmt::Display for Error {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::Busy => "An updater worker or command is already pending",
            Self::NotReady => "Updater bootstrap or foreground is not ready",
            Self::RepeatLimited => "A recent check prevents another attempt yet",
            Self::Cancelled => "The updater request owner was cancelled",
            Self::Timeout => "The updater request deadline expired",
            Self::Bridge => "The updater native bridge is unavailable",
            Self::Worker => "The updater worker failed",
            Self::InvalidResponse => "The updater response is invalid",
            Self::InvalidIdentity => "The installed-package identity is invalid",
            Self::PackageUnavailable => "The installed application package is unavailable",
            Self::SigningUnavailable => "The installed signing identity is unavailable",
            Self::WrongThread => "Package inspection requires a background thread",
            Self::NativeFailure => "Android could not inspect the installed package",
            Self::Storage => "Updater storage is unavailable",
            Self::CorruptState => "Updater storage contains an invalid record",
            Self::StateSchema => "Updater storage uses an unsupported schema",
            Self::Conflict => "The updater revision or operation changed",
            Self::DownloadMismatch => "The system download did not match the owned consent",
            Self::SourceSettingsUnavailable => {
                "Android source settings are unavailable for this request"
            }
            Self::SourceSettingsUnconfirmed => {
                "Android has not yet acknowledged the settings launch"
            }
            Self::SourceCheckUnavailable => "Android source permission could not be confirmed",
            Self::CheckpointRejected => {
                "Reading and settings could not be confirmed before installation"
            }
            Self::InstallForeground => {
                "The focused reader is no longer ready to submit installation"
            }
            Self::InstallSourceBlocked => {
                "Android does not currently allow installation from this source"
            }
            Self::InstallSessionUnavailable => {
                "The exact Android installation session is unavailable"
            }
            Self::InstallArtifactChanged => "The verified APK changed before installation",
            Self::InstallConfirmationUnavailable => {
                "Android's original confirmation is not available"
            }
            Self::InstallConfirmationUnconfirmed => {
                "Android has not acknowledged the confirmation launch"
            }
            Self::NotificationUnavailable => {
                "Optional Android notification access is unavailable in this window"
            }
            Self::InvalidState => "The updater state or command is invalid",
            Self::PersistenceUncertain => "Updater persistence must be reconciled after restart",
            Self::Network => "The release service could not be reached",
            Self::InvalidRelease => "The published release metadata is invalid",
            Self::StaleRelease => "The published release is older than the installed package",
            Self::ResponseTooLarge => "The release service response exceeds its size limit",
            Self::RedirectRejected => "The release service redirect is not allowed",
        })
    }
}

impl std::error::Error for Error {}

impl From<jni::errors::Error> for Error {
    fn from(_error: jni::errors::Error) -> Self {
        Self::Bridge
    }
}
