//! Bounded execution of book preparation outside the UI executor.

use crate::book_loader::{self, PreparedBook};
use ebook_engine::container::CancelCheck;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{watch, Semaphore};

pub(super) const DEADLINE: Duration = Duration::from_secs(10);
static NETWORK_SLOT: Semaphore = Semaphore::const_new(1);
static LOCAL_SLOTS: Semaphore = Semaphore::const_new(2);

/// Failure of the bounded first-scroll preparation service.
#[derive(Debug)]
pub enum ScrollFailure {
    /// The shared preparation pool is unavailable.
    Pool,
    /// The blocking worker did not return normally.
    Worker,
}

impl ScrollFailure {
    /// Existing localized opening error; technical details remain in logical traces.
    #[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument)]
    #[must_use]
    pub fn message(&self) -> String {
        match self {
            Self::Pool | Self::Worker => crate::i18n::tr("error.open_failed"),
        }
    }
}

/// Prepare a source's first scroll document in the same bounded pool as book loading.
///
/// # Errors
/// Returns a handled worker error when the pool or blocking operation is unavailable.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub async fn scroll_html(
    book: Arc<book_loader::ReflowBook>,
) -> Result<Option<Arc<str>>, crate::book_open::ScrollFailure> {
    if book.scroll_cancelled() {
        return Ok(None);
    }
    let permit = LOCAL_SLOTS
        .acquire()
        .await
        .map_err(|_| ScrollFailure::Pool)?;
    tokio::task::spawn_blocking(move || {
        // Keep the existing preparation slot until the complete visitor pass ends.
        let _permit = permit;
        if book.scroll_cancelled() {
            return None;
        }
        book.prepare_scroll_html()
    })
    .await
    .map_err(|_| ScrollFailure::Worker)
}

#[derive(Clone)]
pub(super) struct Owner {
    pub receiver: watch::Receiver<u64>,
    pub id: u64,
    pub libraries: Arc<[crate::settings::LibraryDef]>,
    pub progress: watch::Sender<(u64, Option<u64>)>,
}

impl Owner {
    pub fn current(&self) -> bool {
        *self.receiver.borrow() == self.id
    }
    async fn cancelled(&mut self) {
        while self.current() && self.receiver.changed().await.is_ok() {}
    }
}

#[derive(Debug)]
pub(super) enum Failure {
    Cancelled,
    Timeout,
    Offline,
    Network(String),
    Worker,
    Calibre(crate::library::backend::calibre::error::Error),
    Formats(book_loader::calibre::Choices),
}

/// Prepare cached/local content first, downloading only on a remote cache miss.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) async fn prepare(
    owner: Owner,
    path: String,
    network: bool,
) -> Result<(PreparedBook, bool), Failure> {
    if crate::library::backend::calibre::is_locator(&path) {
        let book = remote(owner, path, false).await?.ok_or(Failure::Worker)?;
        return Ok((book, false));
    }
    if network {
        if let Some(cached) = local(owner.clone(), path.clone(), true).await? {
            return Ok((cached, true));
        }
        let book = remote(owner, path, false).await?.ok_or(Failure::Worker)?;
        Ok((book, false))
    } else {
        let book = local(owner, path, false).await?.ok_or(Failure::Worker)?;
        Ok((book, false))
    }
}

/// Read and parse local/cache content with no UI or persistent publication.
pub(super) async fn local(
    owner: Owner,
    path: String,
    cache: bool,
) -> Result<Option<PreparedBook>, Failure> {
    let mut cancel = owner.clone();
    let operation = async move {
        let permit = LOCAL_SLOTS.acquire().await.map_err(|_| Failure::Worker)?;
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            if !owner.current() {
                return Err(Failure::Cancelled);
            }
            let checkpoint = owner.clone();
            let cancelled: CancelCheck = Arc::new(move || !checkpoint.current());
            let book = if cache {
                book_loader::load_smb_from_cache(&path, cancelled).map(PreparedBook::from)
            } else {
                Some(PreparedBook::from(book_loader::load_book_path(
                    &path, cancelled,
                )))
            };
            if !owner.current() {
                return Err(Failure::Cancelled);
            }
            if cache && book.is_none() && super::network::is_offline() {
                return Err(Failure::Offline);
            }
            Ok(book)
        })
        .await
        .map_err(|_| Failure::Worker)?
    };
    tokio::select! { biased;
        () = cancel.cancelled() => Err(Failure::Cancelled),
        result = operation => result,
    }
}

/// Own a network runtime on a bounded blocking worker, including synchronous DNS.
/// The caller's deadline is on the UI runtime, not this potentially blocked thread.
pub(super) async fn remote(
    owner: Owner,
    path: String,
    revalidate: bool,
) -> Result<Option<PreparedBook>, Failure> {
    let mut cancel = owner.clone();
    let operation = async move {
        let permit = NETWORK_SLOT.acquire().await.map_err(|_| Failure::Worker)?;
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            if !owner.current() { return Err(Failure::Cancelled); }
            if super::network::is_offline() { return Err(Failure::Offline); }
            let checkpoint = owner.clone();
            let cancelled: CancelCheck = Arc::new(move || !checkpoint.current());
            let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|_| Failure::Worker)?;
            runtime.block_on(async move {
                // Share the captured roots without borrowing the cancellation receiver.
                let libraries = Arc::clone(&owner.libraries);
                let progress = owner.progress.clone();
                let mut cancel = owner;
                tokio::select! { biased;
                    () = cancel.cancelled() => Err(Failure::Cancelled),
                    result = async {
                        if crate::library::backend::calibre::is_locator(&path) {
                            match book_loader::calibre::prepare(&path, &libraries, cancelled, &progress).await.map_err(Failure::Calibre)? {
                                book_loader::calibre::Outcome::Prepared(book) => Ok(Some(*book)),
                                book_loader::calibre::Outcome::Choose(choices) => Err(Failure::Formats(choices)),
                            }
                        }
                        else if revalidate { Ok(book_loader::revalidate_smb(&path, &libraries, cancelled).await) }
                        else { book_loader::load_smb_online(&path, &libraries, cancelled).await.map(Some).map_err(Failure::Network) }
                    } => result,
                }
            })
        }).await.map_err(|_| Failure::Worker)?
    };
    tokio::select! { biased;
        () = cancel.cancelled() => Err(Failure::Cancelled),
        result = operation => result,
    }
}
