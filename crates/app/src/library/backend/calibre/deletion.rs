//! One UUID-owned mutation; absence checks never prove an unacknowledged deletion.

#![allow(
    clippy::future_not_send,
    reason = "The App-owned operation reads live UI ownership predicates; network I/O remains asynchronous"
)]

use super::{
    client::session::Session, download, error::Error, identity::Locator, metadata::Record,
};
use crate::{library::calibre_catalogue::Revision, settings::LibraryDef};
use std::sync::Arc;

/// Sanitized removal failure, retaining whether the server could have changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    /// No mutation was sent; correct the input or source before a new confirmation.
    NotSent(Error),
    /// A conclusive server rejection happened before mutation.
    Refused(Error),
    /// The request may have executed; only a read-only check may follow automatically.
    Unknown(Error),
}

/// The exact account revision and canonical source selected by the App owner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scope {
    /// Immutable configured source; never credentials or an arbitrary transport URL.
    pub source: LibraryDef,
    /// App-local authority fence, never a durable permission grant.
    pub revision: Revision,
}

impl Scope {
    /// Check live configuration before sending and after cancelable preparation.
    #[must_use]
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn matches(&self, libraries: &[LibraryDef], revision: Revision) -> bool {
        !self.revision.changing
            && !revision.changing
            && self.revision.epoch == revision.epoch
            && self.revision.refresh == revision.refresh
            && libraries.contains(&self.source)
    }
}

/// Current confirmation metadata. Its private identity cannot be replaced by a card title.
#[derive(Clone)]
pub struct Target {
    scope: Scope,
    record: Arc<Record>,
}

impl Target {
    /// Resolve the selected UUID with protected source credentials; this performs only GET.
    ///
    /// The caller supplies a live ownership predicate, not a captured constant. It must
    /// check `Scope::matches` against current configuration through the operation lifetime.
    ///
    /// # Errors
    /// Reports invalid/session-only identities, changed authority and bounded metadata errors.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub async fn capture(
        path: &str,
        scope: Scope,
        current: impl Fn() -> bool,
    ) -> Result<Self, Error> {
        let key = Locator::parse(path)?;
        if key.uuid.is_none() {
            return Err(Error::IdentityChanged);
        }
        if scope.revision.changing || key.source.locator() != scope.source.uri || !current() {
            return Err(Error::SourceChanged);
        }
        let (session, record) =
            download::checked_metadata(&key, std::slice::from_ref(&scope.source)).await?;
        drop(session);
        if !current() {
            return Err(Error::SourceChanged);
        }
        Ok(Self {
            scope,
            record: Arc::new(record),
        })
    }

    ebook_engine::traceable_const! {
        /// Validated source/account snapshot for App and persistence ownership checks.
        #[must_use]
        #[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument(skip_all))]
        pub fn scope(&self) -> &Scope { &self.scope }
    }

    /// Confirmed book identity and display metadata, including all known server formats.
    #[must_use]
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn record(&self) -> &Record {
        &self.record
    }

    /// Revalidate immediately after explicit confirmation, before persisting the send intent.
    ///
    /// # Errors
    /// Reports authority/identity changes and bounded metadata errors. A changed route requires
    /// a new capture and confirmation, even when the UUID still resolves.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub async fn prepare(&self, current: impl Fn() -> bool) -> Result<Prepared, Error> {
        if !current() {
            return Err(Error::SourceChanged);
        }
        let key = Locator::parse(self.record.identity.locator())?;
        let (session, record) =
            download::checked_metadata(&key, std::slice::from_ref(&self.scope.source)).await?;
        if !current() {
            return Err(Error::SourceChanged);
        }
        if record.id != self.record.id {
            return Err(Error::IdentityChanged);
        }
        Ok(Prepared {
            session,
            target: Self {
                scope: self.scope.clone(),
                record: Arc::new(record),
            },
        })
    }

    /// Read-only reconciliation: successful metadata means present now, never deleted.
    ///
    /// # Errors
    /// HTTP404, access errors, changed UUID and transport errors all retain an unknown outcome.
    /// A successful new target still requires separate user confirmation before `prepare`.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub async fn check(&self, current: impl Fn() -> bool) -> Result<Self, Error> {
        Self::capture(self.record.identity.locator(), self.scope.clone(), current).await
    }
}

/// Freshly verified one-shot command. Consuming it prevents retries of the same command object.
pub struct Prepared {
    session: Session,
    target: Target,
}

impl Prepared {
    ebook_engine::traceable_const! {
        /// Identity that must be durably recorded by the App before calling `send`.
        #[must_use]
        #[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument(skip_all))]
        pub fn target(&self) -> &Target { &self.target }
    }

    /// Delete exactly one server book, without redirect, transport fallback or blind replay.
    ///
    /// The App must first persist the exact intent and keep this future owned through its
    /// terminal result; dropping it after send is an unknown result. Success authorizes a
    /// durable confirmed receipt, not automatic assumptions about local cleanup. The stock
    /// endpoint has no atomic UUID compare-and-delete; preflight cannot eliminate that gap.
    ///
    /// # Errors
    /// Distinguishes no send, authoritative refusal and unknown post-send execution.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub async fn send(mut self, current: impl Fn() -> bool) -> Result<(), Failure> {
        let source = &self.target.scope.source;
        // The source is parsed independently; book routes are never caller-supplied URLs.
        let source = super::source::Source::parse(&source.uri).map_err(Failure::NotSent)?;
        self.session
            .delete_book(source.library(), self.target.record.id, current)
            .await
    }
}
