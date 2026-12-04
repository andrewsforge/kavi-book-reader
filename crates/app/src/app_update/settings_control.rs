//! Narrow Settings facade over the existing Root-owned update state.

use super::{
    check::Status,
    coordinator::{self, view::View},
    error::Error,
    identity::InstalledIdentity,
    journal::Journal,
    preferences::{Controls as PreferenceControls, State as PreferenceState},
    presentation::model::error_label,
    transaction::{Controls as TransactionControls, ViewState},
};
use dioxus::prelude::*;

pub use super::continuation::Permission as NotificationAccess;

type NativeFacts = (Result<InstalledIdentity, Error>, Result<Journal, Error>);

/// The actual package version, including the distinction between pending and failed reads.
pub enum InstalledVersion {
    Loading,
    Known(String),
    Unavailable,
}

/// Device-wide state of the automatic-check switch.
pub enum AutomaticChecks {
    Loading,
    Ready(bool),
    Saving(bool),
    ReadFailed,
    WriteFailed,
}

/// Values read by Settings without making it own a separate updater.
pub struct SettingsView {
    pub installed: InstalledVersion,
    pub automatic: AutomaticChecks,
    pub check_label: Option<&'static str>,
    pub retry_wait_secs: Option<u64>,
    pub busy: bool,
    pub recent: bool,
    pub has_operation: bool,
    pub set_automatic: EventHandler<bool>,
    /// Actual optional Android notice access, independent of automatic checks.
    pub notifications: NotificationAccess,
    /// Explicit Settings action, never an install or discovery request.
    pub request_notifications: EventHandler<()>,
}

/// Subscribe only to the existing coordinator and preference snapshots.
#[must_use]
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn use_view() -> SettingsView {
    let native = use_context::<Resource<NativeFacts>>();
    let checks = use_context::<SyncSignal<View>>();
    let preferences = use_context::<PreferenceControls>();
    let operation = use_context::<TransactionControls>();
    let notices = use_context::<super::continuation::Controls>();
    let installed = match native.read().as_ref() {
        None => InstalledVersion::Loading,
        Some((Ok(identity), _)) => InstalledVersion::Known(identity.version_name.clone()),
        Some((Err(_), _)) => InstalledVersion::Unavailable,
    };
    let preference = *preferences.view.read();
    let automatic = match preference {
        PreferenceState::Loading => AutomaticChecks::Loading,
        PreferenceState::Ready(value) => AutomaticChecks::Ready(value.enabled()),
        PreferenceState::Saving(value) => AutomaticChecks::Saving(value),
        PreferenceState::FailedRead => AutomaticChecks::ReadFailed,
        PreferenceState::FailedWrite => AutomaticChecks::WriteFailed,
    };
    let has_operation = has_work(&operation.view.read());
    let notifications = *notices.permission.read();
    let view = checks.read();
    SettingsView {
        installed,
        automatic,
        check_label: check_label(&view),
        retry_wait_secs: view.retry_wait_secs,
        busy: view.busy,
        recent: view.recent,
        has_operation,
        set_automatic: preferences.set,
        notifications,
        request_notifications: notices.request,
    }
}

/// Dispatch an explicit check, or reopen already-owned native work without HTTP.
/// Returns the localized category of an immediate refusal, if any.
#[must_use]
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn request_check() -> Option<&'static str> {
    let existing = try_consume_context::<TransactionControls>()
        .is_some_and(|control| has_work(&control.view.peek()));
    let admitted = if existing {
        coordinator::show_operation()
    } else {
        coordinator::manual()
    };
    admitted.err().map(error_label)
}

fn has_work(view: &ViewState) -> bool {
    view.reconcile
        || view.journal.as_ref().is_some_and(|value| {
            value
                .as_ref()
                .is_ok_and(|journal| journal.operation.is_some())
        })
}

fn check_label(view: &View) -> Option<&'static str> {
    if view.busy {
        return Some("app_update.checking");
    }
    if let Some(error) = view.command_error {
        return Some(error_label(error));
    }
    view.result.map(|result| match result {
        Ok(Status::Current) => "app_update.current",
        Ok(Status::Newer) => "app_update.offer_title",
        Ok(Status::Unavailable) => "app_update.unavailable",
        Ok(Status::Throttled) => "app_update.throttled",
        Err(error) => error_label(error),
    })
}
