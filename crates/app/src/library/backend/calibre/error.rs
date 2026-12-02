//! Bounded error classes; no server body, secret or authenticated URL is retained.

use crate::i18n::tr;

/// Failures of source validation, connection and protected credential persistence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Malformed base URL, locator or library identifier.
    Address,
    /// No credentials supplied for a protected catalogue.
    AuthenticationRequired,
    /// Credentials were rejected or authentication negotiation exceeded its bound.
    Authentication,
    /// The authentication challenge is unsupported or malformed.
    AuthProtocol,
    /// The account cannot access the requested resource.
    Access,
    /// TLS, DNS, connection or transfer failure.
    Connection,
    /// The server is reachable but returned an unsuccessful server status.
    Server,
    /// The bounded connection deadline expired.
    Timeout,
    /// Unsafe or excessive redirects.
    Redirect,
    /// Malformed, oversized or incompatible library-info response.
    Compatibility,
    /// The response alone exceeded its explicit transfer bound, permitting bounded batch splitting.
    ResponseTooLarge,
    /// The complete demanded scope exceeded its retained metadata or identity budget.
    ScopeLimit,
    /// Protected credential storage could not be read, written or verified.
    Storage,
    /// The addressed browse row is unreadable; only explicit user choice may replace it.
    Navigation,
    /// The selected source changed or was removed before persistence.
    SourceChanged,
    /// Another configured source already uses this locator.
    Duplicate,
    /// A source configuration operation is already committing.
    Busy,
    /// Protected storage could not restore a failed multi-key change.
    StorageRecovery,
    /// Selected book or representation no longer exists.
    Missing,
    /// Current metadata no longer names the captured UUID-backed book.
    IdentityChanged,
    /// The server does not expose the requested book-deletion endpoint.
    DeleteUnavailable,
    /// No currently supported representation is available.
    Unsupported,
}

impl Error {
    /// Translate an error without exposing credentials or raw network responses.
    #[must_use]
    #[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument)]
    pub fn message(self) -> String {
        tr(match self {
            Self::Address => "calibre.error.address",
            Self::AuthenticationRequired => "calibre.error.required",
            Self::Authentication => "calibre.error.auth",
            Self::AuthProtocol => "calibre.error.protocol",
            Self::Access => "calibre.error.access",
            Self::Connection => "calibre.error.connection",
            Self::Server => "calibre.error.server",
            Self::Timeout => "calibre.error.timeout",
            Self::Redirect => "calibre.error.redirect",
            Self::Compatibility | Self::DeleteUnavailable => "calibre.error.compatibility",
            Self::ResponseTooLarge => "calibre.error.response_limit",
            Self::ScopeLimit => "calibre.error.scope_limit",
            Self::Storage => "calibre.error.storage",
            Self::Navigation => "calibre.browse.recover",
            Self::SourceChanged | Self::IdentityChanged => "calibre.error.changed",
            Self::Duplicate => "calibre.error.duplicate",
            Self::Busy => "calibre.error.busy",
            Self::StorageRecovery => "calibre.error.recovery",
            Self::Missing => "calibre.error.missing",
            Self::Unsupported => "calibre.error.unsupported",
        })
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Calibre failure: {self:?}")
    }
}

impl std::error::Error for Error {}
