//! One root-owned admission point for foreground, explicit checks and Later.

mod owner;
pub(super) mod view;

use super::{error::Error, identity::InstalledIdentity, journal::Journal, state::State};
use dioxus::{core::spawn_forever, prelude::*};
use tokio::sync::{mpsc, watch};
use view::{Queued, View};

/// Retained bootstrap facts and coalesced lifecycle gates shared with discovery.
#[derive(Clone, Default)]
pub(super) struct Inputs {
    installed: Option<Result<InstalledIdentity, Error>>,
    checks: Option<Result<State, Error>>,
    bootstrap: bool,
    foreground: bool,
    /// A distinct local interval even if the driver was busy through blur and refocus.
    pub foreground_epoch: u64,
    pub automatic: bool,
    /// Native transaction ownership, independent of the user's automatic preference.
    pub native: NativeAdmission,
}

/// The discovery gate derived from the native journal and its outstanding intent.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum NativeAdmission {
    /// The journal is loading, unavailable or requires reconciliation.
    #[default]
    Unavailable,
    /// The native owner acknowledged an empty journal with no pending intent.
    Idle,
    /// The native owner holds or is considering an exact consent.
    Occupied,
}

impl Inputs {
    ebook_engine::traceable_const! {
        /// Whether the latest native foreground and existing bootstrap gates both permit work.
        #[must_use]
        #[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument(skip_all))]
        pub(super) fn eligible(&self) -> bool {
            self.foreground && self.bootstrap
        }
    }

    ebook_engine::traceable_const! {
        /// An automatic check may not interrupt an accepted native transaction.
        #[must_use]
        #[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument(skip_all))]
        pub(super) fn automatic_ready(&self) -> bool {
            self.automatic && matches!(self.native, NativeAdmission::Idle)
        }
    }
}

/// Bounded UI commands; foreground state uses a separate coalescing watch channel.
#[derive(serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Command {
    /// Check explicitly, or join the one operation already admitted by this owner.
    Manual,
    /// Reopen existing native work without admitting another check.
    #[serde(skip_deserializing)]
    ShowOperation,
    /// Defer the exact currently offered release, acknowledging only a durable write.
    Later { tag: String },
}

#[derive(serde::Deserialize)]
#[serde(untagged)]
enum Message {
    Foreground(bool),
    Action(Command),
}

/// Install the shared owner and its initial foreground snapshot above reader retries.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) fn install(
    native: Resource<(Result<InstalledIdentity, Error>, Result<Journal, Error>)>,
    checks: Resource<Result<State, Error>>,
) {
    let (inputs, receiver) = use_hook(|| watch::channel(Inputs::default()));
    use_context_provider(|| inputs.clone());
    let view = use_signal_sync(View::default);
    use_context_provider(|| view);
    // Capture component-provided context before moving work into Dioxus's outer root scope.
    let discovery = use_context::<mpsc::Sender<super::discovery::Request>>();
    let (commands, task) = use_hook(|| {
        let (sender, commands) = mpsc::channel(1);
        let task = spawn_forever(owner::run(receiver, commands, view, discovery));
        (sender, task)
    });
    use_context_provider(|| commands.clone());
    use_drop(move || task.cancel());
    let startup = inputs.clone();
    use_effect(move || {
        let installed = native.read().as_ref().map(|value| value.0.clone());
        let checks = checks.read().clone();
        startup.send_modify(|value| {
            value.installed = installed;
            value.checks = checks;
        });
    });
    use_future(move || {
        let inputs = inputs.clone();
        let commands = commands.clone();
        async move {
            let mut channel = document::eval(include_str!("coordinator/foreground.js"));
            while let Ok(message) = channel.recv::<Message>().await {
                match message {
                    Message::Foreground(active) => {
                        inputs.send_if_modified(|value| {
                            if value.foreground == active {
                                return false;
                            }
                            value.foreground = active;
                            value.foreground_epoch = value.foreground_epoch.saturating_add(1);
                            true
                        });
                        crate::app::modal::set_update_ready(inputs.borrow().eligible());
                    }
                    Message::Action(command) => {
                        if submit(&commands, view, command).is_err() {
                            #[cfg(all(debug_assertions, feature = "trace_logs"))]
                            tracing::debug!(
                                "Updater UI action was not accepted; feedback is retained"
                            );
                        }
                    }
                }
            }
            inputs.send_modify(|value| value.foreground = false);
            crate::app::modal::set_update_ready(false);
        }
    });
}

/// Forward the existing permission/font bootstrap result; do not start another poller.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn use_bootstrap(ready: bool) {
    let inputs = use_context::<watch::Sender<Inputs>>();
    let updates = inputs.clone();
    use_effect(use_reactive!(|(ready,)| {
        updates.send_if_modified(|value| {
            if value.bootstrap == ready {
                return false;
            }
            value.bootstrap = ready;
            true
        });
        crate::app::modal::set_update_ready(updates.borrow().eligible());
    }));
    use_drop(move || {
        inputs.send_modify(|value| value.bootstrap = false);
        crate::app::modal::set_update_ready(false);
    });
}

/// Route an explicit retry or Settings action through the same check owner.
///
/// # Errors
/// Reports an unavailable owner or an already queued UI action, without starting HTTP.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) fn manual() -> Result<(), Error> {
    submit_from_scope(Command::Manual)
}

/// Reopen the current native presentation instead of starting HTTP.
///
/// # Errors
/// Reports an unavailable or occupied check owner.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) fn show_operation() -> Result<(), Error> {
    submit_from_scope(Command::ShowOperation)
}

/// Record Later through the already-owned check policy store.
///
/// # Errors
/// Reports a closed or occupied mailbox. The check owner validates the tag before saving.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) fn later(tag: String) -> Result<(), Error> {
    submit_from_scope(Command::Later { tag })
}

fn submit_from_scope(command: Command) -> Result<(), Error> {
    let commands = try_consume_context::<mpsc::Sender<Command>>().ok_or(Error::Bridge)?;
    let view = try_consume_context::<SyncSignal<View>>().ok_or(Error::Bridge)?;
    submit(&commands, view, command)
}

fn submit(
    commands: &mpsc::Sender<Command>,
    mut view: SyncSignal<View>,
    command: Command,
) -> Result<(), Error> {
    let queued = match &command {
        Command::Manual => Some(Queued::Manual),
        Command::ShowOperation => Some(Queued::ShowOperation),
        Command::Later { .. } => None,
    };
    if queued.is_some() && view.peek().queued == queued && !commands.is_closed() {
        return Ok(());
    }
    // Only a new user action clears older feedback, never processing an older queued command.
    view.write().command_error = None;
    let result = commands.try_send(command).map_err(|error| match error {
        mpsc::error::TrySendError::Full(_) => Error::Busy,
        mpsc::error::TrySendError::Closed(_) => Error::Bridge,
    });
    if let Err(error) = result {
        view.write().command_error = Some(error);
        #[cfg(feature = "perf_metrics")]
        super::observations::admission::record("rejected", &view.peek(), None);
    } else if queued.is_some() {
        view.write().queued = queued;
    }
    result
}
