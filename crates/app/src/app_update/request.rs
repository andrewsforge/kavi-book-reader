//! One root-owned JNI lane with cancellation-safe result publication.

use super::{
    continuation::Sample,
    download::Report,
    error::Error,
    initialization::Initialization,
    journal::Journal,
    native::{self, JournalCommand, Query},
};
use dioxus::{
    core::{spawn_forever, Task},
    prelude::*,
};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::time::{Duration, Instant};
use tokio::sync::{oneshot, Semaphore};

// The root owns every join; the permit stays with queued JNI dispatch or a running
// native call even if its initiating scope disappears or stops waiting.
static ACTIVE: GlobalSignal<Option<Task>> = Signal::global(|| None);
static WORKER: Semaphore = Semaphore::const_new(1);

struct Owner(Arc<AtomicBool>);

impl Drop for Owner {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

/// Initialize native package/journal facts once, from an application-owned scope.
///
/// The application root drains its blocking worker even when the caller's scope
/// disappears. The admission deadline bounds the caller, including native dispatch.
/// Timeout cancels publication, not a queued JNI callback or an Android Binder call;
/// the root drains its joins and no new request is admitted until the slot is released.
///
/// # Errors
/// Returns Busy without queueing, a deadline/channel failure, cancellation, or a
/// bounded platform/identity failure. Must run inside the owning Dioxus runtime.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) async fn initialize() -> Result<Initialization, Error> {
    run(Query::Initialize, Initialization::decode).await
}

/// Reconcile or change only the native journal through the ordered JNI lane.
///
/// A timeout does not imply that Android did not commit the request. Reconcile
/// with a snapshot before any subsequent mutation.
///
/// # Errors
/// Reports a bounded admission, worker or native journal error.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) async fn journal(command: JournalCommand) -> Result<Journal, Error> {
    run(Query::Journal(command), Journal::decode).await
}

/// Advance or sample the journal-owned download through the same bounded JNI lane.
///
/// # Errors
/// Refuses a busy lane, uncertain native state, or an invalid journal/sample reply.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) async fn observe_download(revision: u64) -> Result<Report, Error> {
    run(
        Query::Journal(JournalCommand::ObserveDownload { revision }),
        Report::decode,
    )
    .await
}

/// Read the live continuation or ask Android to open its optional permission prompt.
///
/// # Errors
/// Refuses an occupied native lane, an unavailable window or an invalid reply.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) async fn continuation(request_permission: bool) -> Result<Sample, Error> {
    run(Query::Continuation { request_permission }, Sample::decode).await
}

async fn run<T: Send + 'static>(
    command: Query,
    decode: fn(&str) -> Result<T, Error>,
) -> Result<T, Error> {
    if ACTIVE.peek().is_some() {
        return Err(Error::Busy);
    }
    let permit = WORKER.try_acquire().map_err(|_| Error::Busy)?;
    let budget = if matches!(
        command,
        Query::Journal(JournalCommand::VerifyDownload { .. } | JournalCommand::StageInstall(_))
    ) {
        // The native lane may stream a bounded APK and invoke Android package parsing.
        Duration::from_mins(1)
    } else {
        Duration::from_secs(10)
    };
    let deadline = Instant::now() + budget;
    let owner = Owner(Arc::new(AtomicBool::new(true)));
    let current = Arc::clone(&owner.0);
    let (send, receive) = oneshot::channel();
    let task = spawn_forever(async move {
        let result = native::execute(command, decode, current, permit, deadline).await;
        *ACTIVE.write() = None;
        if send.send(result).is_err() {
            #[cfg(all(debug_assertions, feature = "trace_logs"))]
            tracing::debug!("Installed-package reply discarded after caller cancellation");
        }
    });
    *ACTIVE.write() = Some(task);
    let result = tokio::time::timeout_at(tokio::time::Instant::from_std(deadline), receive)
        .await
        .map_err(|_| Error::Timeout)?
        .map_err(|_| Error::Bridge)?;
    // A ready receiver can win a poll after its timer has elapsed. The admission
    // deadline remains authoritative even if the UI executor was suspended.
    if Instant::now() >= deadline {
        Err(Error::Timeout)
    } else {
        result
    }
}
