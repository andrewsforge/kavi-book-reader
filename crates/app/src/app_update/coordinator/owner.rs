//! Serial admission, result publication and durable policy updates for one Root.

use super::{view::View, Command, Inputs};
use crate::app_update::{
    check::Status,
    discovery::Request,
    error::Error,
    http,
    identity::InstalledIdentity,
    schedule::{self, Timeline},
    state::{deferred::Deferred, window::Window, State},
    storage,
};
use dioxus::prelude::*;
use std::{
    future::pending,
    time::{Duration, Instant},
};
use tokio::sync::{mpsc, oneshot, watch};

type Reply = Result<(State, Status), Error>;

struct Flight {
    response: Option<oneshot::Receiver<Reply>>,
    settled: oneshot::Receiver<()>,
    revision: u64,
}

struct Owner {
    installed: InstalledIdentity,
    discovery: mpsc::Sender<Request>,
    eligibility: watch::Receiver<Inputs>,
    state: State,
    timeline: Timeline,
    view: SyncSignal<View>,
    flight: Option<Flight>,
    last: Option<Result<Status, Error>>,
    deferred: Option<String>,
    disabled: bool,
}

/// Await initialization once, then retain one event loop and at most one due wakeup.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) async fn run(
    mut inputs: watch::Receiver<Inputs>,
    mut commands: mpsc::Receiver<Command>,
    mut view: SyncSignal<View>,
    discovery: mpsc::Sender<Request>,
) {
    let startup = loop {
        let value = inputs.borrow_and_update().clone();
        if let (Some(installed), Some(checks)) = (value.installed, value.checks) {
            break installed.and_then(|installed| checks.map(|checks| (installed, checks)));
        }
        if inputs.changed().await.is_err() {
            return;
        }
    };
    let mut owner = match initialize(startup, view, discovery, inputs.clone()).await {
        Ok(owner) => owner,
        Err(error) => {
            storage::settled().await;
            {
                let mut view = view.write();
                view.queued = None;
                view.result = Some(Err(error));
            }
            #[cfg(feature = "perf_metrics")]
            observe("disabled", &view.peek(), None);
            return;
        }
    };
    #[cfg(feature = "perf_metrics")]
    observe("initialized", &view.peek(), Some(&owner.state));
    loop {
        let (eligible, automatic) = {
            let value = inputs.borrow_and_update();
            (value.eligible(), value.automatic_ready())
        };
        if !automatic && owner.view.peek().offer.is_some() && !owner.view.peek().manual {
            owner.view.write().offer = None;
        }
        let waiting = !owner.disabled && automatic && eligible && owner.flight.is_none();
        let delay = owner
            .timeline
            .automatic_remaining()
            .min(Duration::from_millis(schedule::DAY_MS));
        let (reply, completion) = match &mut owner.flight {
            Some(flight) => (flight.response.as_mut(), Some(&mut flight.settled)),
            None => (None, None),
        };
        tokio::select! {
            biased;
            result = response(reply) => owner.result(result),
            changed = inputs.changed() => { if changed.is_err() { break; } },
            // Drain the response and completion before a new action can replace feedback.
            completion = settled(completion) => {
                let result = match completion {
                    Ok(()) => owner.finish().await,
                    Err(error) => { owner.flight = None; Err(error) },
                };
                if let Err(error) = result {
                    storage::settled().await;
                    owner.disable(error);
                }
            },
            command = commands.recv() => {
                let Some(command) = command else { break; };
                match command {
                    Command::Manual => owner.manual(eligible),
                    Command::ShowOperation => {
                        let mut view = owner.view.write();
                        view.queued = None;
                        view.manual_sequence = view.manual_sequence.saturating_add(1);
                        view.manual = false;
                    }
                    Command::Later { tag } => {
                        if let Err(error) = owner.later(tag).await {
                            storage::settled().await;
                            owner.disable(error);
                        }
                    }
                }
            }
            () = tokio::time::sleep(delay), if waiting => {
                if owner.timeline.automatic_remaining().is_zero() { owner.start(false); }
            }
        }
    }
}

async fn initialize(
    startup: Result<(InstalledIdentity, State), Error>,
    view: SyncSignal<View>,
    discovery: mpsc::Sender<Request>,
    eligibility: watch::Receiver<Inputs>,
) -> Result<Owner, Error> {
    let (installed, mut state) = startup?;
    let now = http::wall_time_ms()?;
    if schedule::initialize(&mut state, now) {
        state = storage::save(state).await?;
    }
    let timeline = Timeline::from_state(&state, http::wall_time_ms()?);
    Ok(Owner {
        installed,
        discovery,
        eligibility,
        state,
        timeline,
        view,
        flight: None,
        last: None,
        deferred: None,
        disabled: false,
    })
}

async fn response(receiver: Option<&mut oneshot::Receiver<Reply>>) -> Reply {
    match receiver {
        Some(receiver) => receiver.await.unwrap_or(Err(Error::Bridge)),
        None => pending().await,
    }
}

async fn settled(receiver: Option<&mut oneshot::Receiver<()>>) -> Result<(), Error> {
    match receiver {
        Some(receiver) => receiver.await.map_err(|_| Error::Bridge),
        None => pending().await,
    }
}

impl Owner {
    fn start(&mut self, manual: bool) {
        if !manual && !self.eligibility.borrow().automatic_ready() {
            return;
        }
        let (response, receive) = oneshot::channel();
        let (settled, completion) = oneshot::channel();
        let request = Request {
            installed: self.installed.clone(),
            eligibility: self.eligibility.clone(),
            deadline: Instant::now() + http::CHECK_TIMEOUT,
            response,
            settled,
        };
        if self.discovery.try_send(request).is_err() {
            self.disable(Error::Busy);
            return;
        }
        self.flight = Some(Flight {
            response: Some(receive),
            settled: completion,
            revision: self.state.revision,
        });
        let (offer, command_error, manual_sequence, later_ack, queued) = {
            let view = self.view.peek();
            (
                view.offer.clone(),
                view.command_error,
                view.manual_sequence,
                view.later_ack,
                view.queued,
            )
        };
        self.view.set(View {
            busy: true,
            manual,
            manual_sequence,
            later_ack,
            queued,
            offer,
            command_error,
            ..View::default()
        });
        #[cfg(feature = "perf_metrics")]
        observe("admitted", &self.view.peek(), Some(&self.state));
    }

    fn manual(&mut self, eligible: bool) {
        {
            let mut view = self.view.write();
            view.queued = None;
            view.manual_sequence = view.manual_sequence.saturating_add(1);
            view.manual = true;
        }
        if !eligible || self.disabled {
            if !self.disabled && self.view.peek().command_error.is_none() {
                self.view.write().command_error = Some(Error::NotReady);
            }
            #[cfg(feature = "perf_metrics")]
            observe("ineligible", &self.view.peek(), Some(&self.state));
            return;
        }
        if self.flight.is_some() {
            self.view.write().manual = true;
            #[cfg(feature = "perf_metrics")]
            observe("joined", &self.view.peek(), Some(&self.state));
            return;
        }
        if !self.timeline.manual_remaining().is_zero() {
            let local = self.timeline.server_remaining().is_zero();
            {
                let mut view = self.view.write();
                view.manual = true;
                view.recent = true;
                view.retry_wait_secs = retry_wait(&self.timeline);
                view.result = if local {
                    Some(self.last.unwrap_or(Err(Error::RepeatLimited)))
                } else {
                    Some(Ok(Status::Throttled))
                };
                if !local {
                    view.offer = None;
                }
            }
            // A confirmed recent candidate can be offered again without a new GET.
            if local && self.last == Some(Ok(Status::Newer)) {
                self.offer();
            }
            #[cfg(feature = "perf_metrics")]
            observe("recent", &self.view.peek(), Some(&self.state));
            return;
        }
        self.start(true);
    }

    fn result(&mut self, result: Reply) {
        if let Some(flight) = &mut self.flight {
            flight.response = None;
        }
        self.last = Some(result.map(|(_, status)| status));
        {
            let mut view = self.view.write();
            view.result = self.last;
            if self.last != Some(Ok(Status::Newer)) {
                view.offer = None;
            }
        }
        #[cfg(feature = "perf_metrics")]
        observe("result", &self.view.peek(), Some(&self.state));
    }

    async fn finish(&mut self) -> Result<(), Error> {
        let Some(flight) = self.flight.take() else {
            return Ok(());
        };
        let mut state = storage::load().await?;
        let now = http::wall_time_ms()?;
        if state.revision == flight.revision && !matches!(self.last, Some(Ok(Status::Throttled))) {
            let error = self.last.and_then(Result::err).unwrap_or(Error::Storage);
            if !matches!(
                error,
                Error::Timeout | Error::Network | Error::Worker | Error::NotReady
            ) {
                return Err(error);
            }
            // A healthy unchanged record needs a bounded retry, not a process-wide latch.
            schedule::attempt(&mut state, now)?;
            schedule::complete(&mut state, Err(error), now)?;
            state = storage::save(state).await?;
        }
        self.timeline = Timeline::from_state(&state, http::wall_time_ms()?);
        self.state = state;
        {
            let mut view = self.view.write();
            view.busy = false;
            view.retry_wait_secs = retry_wait(&self.timeline);
        }
        if let Some(tag) = self.deferred.take() {
            self.persist_later(tag).await?;
        }
        self.offer();
        #[cfg(feature = "perf_metrics")]
        observe("settled", &self.view.peek(), Some(&self.state));
        Ok(())
    }

    fn offer(&mut self) {
        let manual = self.view.peek().manual;
        if self.disabled
            || self.last != Some(Ok(Status::Newer))
            || (!manual && !self.eligibility.borrow().automatic_ready())
        {
            self.view.write().offer = None;
            return;
        }
        let Some(cache) = &self.state.cache else {
            self.view.write().offer = None;
            return;
        };
        let suppressed = self.timeline.deferred()
            && self
                .state
                .deferred
                .as_ref()
                .is_some_and(|value| value.tag == cache.candidate.tag);
        self.view.write().offer = if !suppressed || manual {
            Some(cache.clone())
        } else {
            None
        };
    }

    async fn later(&mut self, tag: String) -> Result<(), Error> {
        if self
            .view
            .peek()
            .offer
            .as_ref()
            .is_none_or(|value| value.candidate.tag != tag)
        {
            if self.view.peek().command_error.is_none() {
                self.view.write().command_error = Some(Error::Conflict);
            }
            return Ok(());
        }
        // Clear only earlier manual interest. A later joined Manual sets it again.
        self.view.write().manual = false;
        if self.flight.is_some() {
            // Keep the offer visible until this deferred write is acknowledged.
            self.deferred = Some(tag);
        } else {
            self.persist_later(tag).await?;
        }
        Ok(())
    }

    async fn persist_later(&mut self, tag: String) -> Result<(), Error> {
        let now = http::wall_time_ms()?;
        let mut state = self.state.clone();
        state.deferred = Some(Deferred {
            tag,
            window: Window {
                anchor_ms: now,
                delay_ms: schedule::DAY_MS,
            },
        });
        self.state = storage::save(state).await?;
        self.timeline.defer();
        {
            let mut view = self.view.write();
            view.offer = None;
            view.later_ack = view.later_ack.saturating_add(1);
        }
        #[cfg(feature = "perf_metrics")]
        observe("deferred", &self.view.peek(), Some(&self.state));
        Ok(())
    }

    fn disable(&mut self, error: Error) {
        self.disabled = true;
        self.view.write().busy = false;
        self.view.write().result = Some(Err(error));
        self.view.write().offer = None;
        #[cfg(feature = "perf_metrics")]
        observe("disabled", &self.view.peek(), Some(&self.state));
    }
}

fn retry_wait(timeline: &Timeline) -> Option<u64> {
    let delay = timeline.manual_remaining();
    let seconds = delay
        .as_secs()
        .saturating_add(u64::from(delay.subsec_nanos() != 0));
    (seconds > 0).then_some(seconds)
}

#[cfg(feature = "perf_metrics")]
fn observe(phase: &'static str, view: &View, state: Option<&State>) {
    crate::app_update::observations::admission::record(phase, view, state);
}
