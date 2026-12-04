//! One root-owned presentation for discovery feedback and the native operation.

pub(super) mod model;

use super::{
    coordinator::{self, view::View},
    dialog::UpdateDialog,
    error::Error,
    identity::InstalledIdentity,
    journal::Journal,
    transaction::{Controls, Intent},
};
use dioxus::prelude::*;
use model::{Action, Hidden};

type NativeFacts = (Result<InstalledIdentity, Error>, Result<Journal, Error>);

/// Render above the retried reader without transferring ownership to any lower panel.
#[component]
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn UpdatePresentation() -> Element {
    let native = use_context::<Resource<NativeFacts>>();
    let check = use_context::<SyncSignal<View>>();
    let transaction = use_context::<Controls>();
    let mut hidden = use_signal(Hidden::default);
    let mut deferring = use_signal(|| None::<(String, u64)>);
    let mut local_error = use_signal(|| None::<Error>);
    use_effect(move || {
        let check = check.read();
        let keep = deferring.peek().as_ref().is_some_and(|(tag, ack)| {
            // Errors from other commands cannot release an admitted Later choice.
            check.later_ack == *ack
                && check
                    .offer
                    .as_ref()
                    .is_some_and(|offer| offer.candidate.tag == *tag)
        });
        if !keep && deferring.peek().is_some() {
            deferring.set(None);
        }
    });
    let on_action = use_callback(move |action: Action| {
        let result = match action {
            Action::Later(tag) => {
                // A stale event may arrive after consent was admitted or acknowledged.
                let blocked = {
                    let native = transaction.view.peek();
                    native.pending.is_some()
                        || native.reconcile
                        || native.journal.as_ref().is_some_and(|snapshot| {
                            snapshot
                                .as_ref()
                                .is_ok_and(|value| value.operation.is_some())
                        })
                };
                if blocked || deferring.peek().is_some() {
                    return;
                }
                let ack = check.peek().later_ack;
                coordinator::later(tag.clone()).map(|()| deferring.set(Some((tag, ack))))
            }
            Action::CloseCheck(sequence) => {
                hidden.write().check = Some(sequence);
                Ok(())
            }
            Action::HideRecovery(sequence) => {
                hidden.write().recovery = Some(sequence);
                Ok(())
            }
            Action::HideOperation(generation, sequence) => {
                hidden.write().operation = Some((generation, sequence));
                Ok(())
            }
            Action::Recheck => coordinator::manual(),
            Action::Native(intent) => {
                // The old consent button can still have an event queued after Later.
                if matches!(&intent, Intent::Accept { .. }) && deferring.peek().is_some() {
                    return;
                }
                hidden.write().recovery = None;
                transaction.action.call(intent);
                Ok(())
            }
        };
        local_error.set(result.err());
    });

    let frame = {
        let facts = native.read();
        let installed = facts
            .as_ref()
            .and_then(|(installed, _)| installed.as_ref().ok());
        model::project(
            &check.read(),
            &transaction.view.read(),
            installed,
            hidden(),
            deferring.read().is_some(),
            local_error(),
        )
    };
    let Some(frame) = frame else {
        return rsx! {};
    };
    let key = frame.subject.clone().unwrap_or_else(|| "check".to_owned());
    rsx! { UpdateDialog { key: "{key}", frame: Box::new(frame), on_action } }
}
