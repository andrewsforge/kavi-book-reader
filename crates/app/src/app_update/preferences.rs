//! Acknowledged automatic-check policy, independent of the manual and native lanes.

use super::coordinator::Inputs;
use crate::settings::automatic_update::{self, Failure, Preference};
use dioxus::prelude::*;
use tokio::sync::watch;

/// The effective preference is unknown until a startup read or write is acknowledged.
#[derive(Clone, Copy, Default)]
pub(super) enum State {
    #[default]
    Loading,
    Ready(Preference),
    Saving(bool),
    FailedRead,
    FailedWrite,
}

/// Shared control retains its worker when the Settings panel closes.
#[derive(Clone, Copy)]
pub(super) struct Controls {
    pub view: SyncSignal<State>,
    pub set: EventHandler<bool>,
}

/// Read once in Root and publish only acknowledged values to automatic admission.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) fn install() {
    let mut view = use_signal_sync(State::default);
    let inputs = use_context::<watch::Sender<Inputs>>();
    let startup = inputs.clone();
    use_future(move || {
        let inputs = startup.clone();
        async move {
            let result = tokio::task::spawn_blocking(automatic_update::read)
                .await
                .unwrap_or(Err(Failure::Unavailable));
            #[cfg(feature = "perf_metrics")]
            observe("automatic_update_preference_read", result);
            let allowed = result.is_ok_and(Preference::enabled);
            view.set(result.map_or(State::FailedRead, State::Ready));
            forward(&inputs, allowed);
        }
    });
    let set = use_callback(move |enabled: bool| {
        let State::Ready(previous) = *view.peek() else {
            return;
        };
        if enabled == previous.enabled() {
            return;
        }
        // Pause admission while the durable state is not known, in either direction.
        forward(&inputs, false);
        view.set(State::Saving(enabled));
        let inputs = inputs.clone();
        spawn(async move {
            let result =
                tokio::task::spawn_blocking(move || automatic_update::save(previous, enabled))
                    .await
                    .unwrap_or(Err(Failure::Uncertain));
            #[cfg(feature = "perf_metrics")]
            observe("automatic_update_preference_write", result);
            let allowed = result.is_ok_and(Preference::enabled);
            view.set(result.map_or(State::FailedWrite, State::Ready));
            forward(&inputs, allowed);
        });
    });
    use_context_provider(|| Controls { view, set });
}

fn forward(inputs: &watch::Sender<Inputs>, enabled: bool) {
    inputs.send_if_modified(|value| {
        if value.automatic == enabled {
            return false;
        }
        value.automatic = enabled;
        true
    });
}

#[cfg(feature = "perf_metrics")]
fn observe(operation: &'static str, result: Result<Preference, Failure>) {
    crate::perf_metrics::record(crate::perf_metrics::Event::SettingsStorage {
        operation,
        success: result.is_ok(),
        failure: result.err().map(|error| format!("{error:?}")),
    });
}
