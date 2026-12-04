//! Root-owned bounded check commands; no startup polling or installer actions.

use super::{
    check::{self, Status},
    error::Error,
    http,
    identity::InstalledIdentity,
    schedule,
    state::{window::Window, State},
    storage,
};
use dioxus::{core::spawn_forever, prelude::*};
use tokio::sync::{mpsc, oneshot, watch};

/// One admitted check; success requires durable writes, while caller timeout does not cancel them.
pub(super) struct Request {
    /// Actual package identity obtained by the existing native boundary.
    pub installed: InstalledIdentity,
    /// Rechecked after storage awaits and immediately before the first network request.
    pub eligibility: watch::Receiver<super::coordinator::Inputs>,
    /// Deadline captured by the admitting coordinator, before any mailbox wait.
    pub deadline: std::time::Instant,
    /// Receiver ownership does not control the root worker's lifetime.
    pub response: oneshot::Sender<Result<(State, Status), Error>>,
    /// A separate acknowledgement after all accepted work actually settles.
    pub settled: oneshot::Sender<()>,
}

/// Retain a capacity-one mailbox and its worker above the reader error boundary.
///
/// This registers the discovery backend without making a network request. T-004
/// owns foreground/cadence admission; Settings will use that same owner. Dropping
/// a caller never cancels a begun store write or detaches a parsing worker.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) fn install() {
    let (sender, task) = use_hook(|| {
        let (sender, mut receiver) = mpsc::channel::<Request>(1);
        let task = spawn_forever(async move {
            while let Some(request) = receiver.recv().await {
                execute(request).await;
            }
        });
        (sender, task)
    });
    use_context_provider(|| sender);
    // This scope is Root itself, not a removable book, panel or diagnostic caller.
    use_drop(move || task.cancel());
}

async fn execute(request: Request) {
    #[cfg(feature = "perf_metrics")]
    let started = std::time::Instant::now();
    let mut response = Some(request.response);
    let mut client = http::Client::new(request.deadline);
    let result = match &mut client {
        Ok(client) => {
            let deadline = tokio::time::Instant::from_std(client.deadline);
            let operation = run(request.installed.version_code, client, &request.eligibility);
            tokio::pin!(operation);
            tokio::select! {
                biased;
                () = tokio::time::sleep_until(deadline) => {
                    if let Some(send) = response.take() {
                        if send.send(Err(Error::Timeout)).is_err() {
                            #[cfg(all(debug_assertions, feature = "trace_logs"))]
                            tracing::debug!("Release deadline reached without a waiting caller");
                        }
                    }
                    // The caller's timeout never drops an already admitted parser or disk join.
                    operation.await.and(Err(Error::Timeout))
                }
                result = &mut operation => result,
            }
        }
        Err(error) => Err(*error),
    };
    #[cfg(feature = "perf_metrics")]
    let observed = result
        .as_ref()
        .map(|(state, status)| (state.revision, *status))
        .map_err(|error| *error);
    // A completed caller outcome must not wait for a disk worker that already timed out.
    if let Some(send) = response {
        if send.send(result).is_err() {
            #[cfg(all(debug_assertions, feature = "trace_logs"))]
            tracing::debug!("Release discovery settled after its caller stopped waiting");
        }
    }
    storage::settled().await;
    #[cfg(feature = "perf_metrics")]
    super::observations::discovery::record(&observed, client.as_ref().ok(), started.elapsed());
    if request.settled.send(()).is_err() {
        #[cfg(all(debug_assertions, feature = "trace_logs"))]
        tracing::debug!("Release discovery settled after its root coordinator closed");
    }
}

async fn run(
    installed: u64,
    client: &mut http::Client,
    eligibility: &watch::Receiver<super::coordinator::Inputs>,
) -> Result<(State, Status), Error> {
    client.ensure_current()?;
    let mut state = storage::load().await?;
    client.ensure_current()?;
    let now = http::wall_time_ms()?;
    if state
        .server_cooldown
        .as_ref()
        .is_some_and(|window| window.remaining_ms(now) > 0)
    {
        return Ok((state, Status::Throttled));
    }
    schedule::attempt(&mut state, now)?;
    state = storage::save(state).await?;
    // Do not start a first GET after the app left foreground during either disk await.
    let eligible = eligibility.borrow().eligible();
    let fetched = if eligible {
        // Keep the durable snapshot intact while the owned parser may consume a 304 copy.
        check::fetch(client, installed, state.cache.clone())
            .await
            .and_then(|value| {
                client.ensure_current()?;
                Ok(value)
            })
    } else {
        Err(Error::NotReady)
    };
    let now = http::wall_time_ms()?;
    // Even malformed metadata must not erase a server limit observed before parsing.
    let cooldown_ms = client
        .cooldown_ms
        .max(fetched.as_ref().ok().and_then(|value| value.cooldown_ms));
    state.server_cooldown = cooldown_ms.map(|until| Window {
        anchor_ms: now,
        delay_ms: until.saturating_sub(now),
    });
    let fetched = match fetched {
        Ok(value) => value,
        Err(error) => {
            schedule::complete(&mut state, Err(error), now)?;
            storage::save(state).await?;
            return Err(error);
        }
    };
    if matches!(fetched.status, Status::Current | Status::Newer) {
        if fetched.cache.is_none() {
            return Err(Error::InvalidRelease);
        }
        if fetched.reused && fetched.cache != state.cache {
            return Err(Error::Conflict);
        }
        state.cache = fetched.cache;
        state.last_success_ms = Some(now);
    }
    schedule::complete(&mut state, Ok(fetched.status), now)?;
    let state = storage::save(state).await?;
    client.ensure_current()?;
    Ok((state, fetched.status))
}
