//! App-owned Calibre confirmation/recovery; a dismissed panel cannot drop the mutation future.

mod operation;
mod recovery;
mod selection;
mod surface;
pub(in crate::app) use surface::Surface;

use super::super::{Recovery, State};
use crate::{
    history::{
        calibre::deletion::{Phase as Durable, Receipt},
        writer,
    },
    library::{
        backend::calibre::{
            deletion::{Scope, Target},
            error::Error,
            identity::Locator,
        },
        calibre_catalogue,
    },
    settings,
};
use dioxus::prelude::*;

/// Operation states distinguish a new confirmation, unknown wire outcome and cleanup-only retry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::app) enum Phase {
    Inspecting,
    Ready,
    Sending,
    Checking,
    Unknown,
    Confirming,
    Cleaning,
    Refused,
    CleanupFailed,
}
impl Phase {
    pub(super) const fn busy(self) -> bool {
        matches!(
            self,
            Self::Inspecting | Self::Sending | Self::Checking | Self::Confirming | Self::Cleaning
        )
    }
}

#[derive(Clone)]
pub(in crate::app) struct Record {
    pub serial: u64,
    pub logical: String,
    pub target: Option<Target>,
    pub receipt: Option<Receipt>,
    pub phase: Phase,
    pub error: Option<String>,
}

/// One App-lifetime operation owner; UI adapters receive handles, not destructive futures.
#[derive(Clone, Copy, PartialEq)]
pub(in crate::app) struct Control {
    pub record: Signal<Option<Record>>,
    pub shown: Signal<bool>,
    pub recovery_error: Signal<Option<String>>,
    pub select: Callback<String>,
    pub confirm: Callback<()>,
    pub check: Callback<()>,
    pub dismiss: Callback<()>,
    pub retry_recovery: Callback<()>,
    pub recovering: Signal<bool>,
    pub recovery: Signal<Recovery>,
    pub pending: Signal<bool>,
}

fn scope_for(path: &str, cfg: Signal<settings::Settings>) -> Result<Scope, Error> {
    let key = Locator::parse(path)?;
    if key.uuid.is_none() {
        return Err(Error::IdentityChanged);
    }
    let source = cfg
        .peek()
        .libraries
        .iter()
        .find(|source| source.uri == key.source.locator())
        .cloned()
        .ok_or(Error::SourceChanged)?;
    let revision = calibre_catalogue::revision(source.id);
    if revision.changing {
        return Err(Error::Busy);
    }
    Ok(Scope { source, revision })
}

fn current(scope: &Scope, cfg: Signal<settings::Settings>) -> bool {
    scope.matches(
        &cfg.peek().libraries,
        calibre_catalogue::revision(scope.source.id),
    )
}

/// Only handles needed by this App-owned operation, not the complete library state.
#[derive(Clone, Copy)]
struct Owner {
    record: Signal<Option<Record>>,
    shown: Signal<bool>,
    serial: Signal<u64>,
    recovering: Signal<bool>,
    pending: Signal<bool>,
    recovery_error: Signal<Option<String>>,
    cfg: Signal<settings::Settings>,
    deleting: Signal<Option<String>>,
    recent: Signal<Vec<crate::library::BookEntry>>,
    recovery: Signal<Recovery>,
    cancel_path: Callback<String>,
}

/// Install one unconditional set of App-owned recovery, capture and mutation hooks.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(in crate::app) fn install(
    state: &State,
    cfg: Signal<settings::Settings>,
    cancel_path: Callback<String>,
) -> Control {
    let mut record = use_signal(|| None::<Record>);
    let mut shown = use_signal(|| false);
    let serial = use_signal(|| 0_u64);
    let recovering = use_signal(|| false);
    let pending = use_signal(|| false);
    let recovery_error = use_signal(|| None::<String>);
    let owner = Owner {
        record,
        shown,
        serial,
        recovering,
        pending,
        recovery_error,
        cfg,
        deleting: state.deleting,
        recent: state.recent,
        recovery: state.recovery,
        cancel_path,
    };
    let retry_recovery = recovery::install(&owner);
    use_effect(move || retry_recovery.call(()));
    let select = selection::install(&owner);
    let check = selection::check(&owner);
    let confirm = operation::install(owner);
    let dismiss = use_callback(move |()| {
        if record.peek().as_ref().is_some_and(|value| {
            matches!(
                value.phase,
                Phase::Sending | Phase::Confirming | Phase::Cleaning
            )
        }) {
            return;
        }
        shown.set(false);
        if record
            .peek()
            .as_ref()
            .is_some_and(|value| value.receipt.is_none())
        {
            record.set(None);
        }
    });

    let control = Control {
        record,
        shown,
        recovery_error,
        select,
        confirm,
        check,
        dismiss,
        retry_recovery,
        recovering,
        recovery: state.recovery,
        pending,
    };
    use_context_provider(move || control);
    control
}
