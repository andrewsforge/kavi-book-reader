//! Device-wide update controls; no book override or discovery owner is created here.

use crate::{
    app_update::settings_control::{self, AutomaticChecks, InstalledVersion, NotificationAccess},
    i18n::tr,
};
use dioxus::prelude::*;

/// The same Settings block is available on Welcome and during reading.
#[component]
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) fn Updates() -> Element {
    let view = settings_control::use_view();
    let mut refused = use_signal(|| None::<&'static str>);
    let installed = match view.installed {
        InstalledVersion::Loading => tr("app_update.version_loading"),
        InstalledVersion::Known(version) => version,
        InstalledVersion::Unavailable => tr("app_update.version_unavailable"),
    };
    let (checked, editable, preference_label) = match view.automatic {
        AutomaticChecks::Loading => (false, false, Some("app_update.preference_loading")),
        AutomaticChecks::Ready(enabled) => (enabled, true, None),
        AutomaticChecks::Saving(enabled) => (enabled, false, Some("app_update.preference_saving")),
        AutomaticChecks::ReadFailed => (false, false, Some("app_update.preference_unavailable")),
        AutomaticChecks::WriteFailed => (false, false, Some("app_update.preference_failed")),
    };
    let button = if view.has_operation {
        "app_update.show_operation"
    } else {
        "app_update.check_now"
    };
    let set = view.set_automatic;
    let notification_action = view.request_notifications;
    let notice_label = match view.notifications {
        NotificationAccess::Loading => "app_update.notices_loading",
        NotificationAccess::Enabled => "app_update.notices_enabled",
        NotificationAccess::Requestable | NotificationAccess::Disabled => {
            "app_update.notices_disabled"
        }
        NotificationAccess::Unavailable => "app_update.notices_unavailable",
    };
    let immediate_error = refused();
    let check_label = view.check_label.or(immediate_error);
    rsx! {
        div { class: "set-group", id: "kavi-settings-update-title", {tr("app_update.settings_title")} }
        section { class: "set-card set-update-card", aria_labelledby: "kavi-settings-update-title",
            div { class: "set-row",
                div { class: "set-label",
                    div { {tr("app_update.installed_version")} }
                    small { class: "set-update-detail", "{installed}" }
                }
                button { class: "set-field set-update-check", r#type: "button",
                    aria_busy: if view.busy && !view.has_operation { "true" } else { "false" },
                    onclick: move |_| refused.set(settings_control::request_check()),
                    {tr(button)}
                }
            }
            label { class: "set-row set-update-toggle",
                span { class: "set-label",
                    span { id: "kavi-settings-update-toggle-label", {tr("app_update.auto_checks")} }
                    small { class: "set-update-detail", id: "kavi-settings-update-toggle-hint", {tr("app_update.auto_hint")} }
                }
                input { r#type: "checkbox", role: "switch", checked,
                    disabled: !editable,
                    aria_labelledby: "kavi-settings-update-toggle-label",
                    aria_describedby: "kavi-settings-update-toggle-hint kavi-settings-update-store",
                    onchange: move |event| set.call(event.checked()),
                }
            }
            div { class: "set-row",
                div { class: "set-label",
                    div { {tr("app_update.notices_title")} }
                    small { class: "set-update-detail", role: "status", {tr(notice_label)} }
                }
                if view.notifications == NotificationAccess::Requestable {
                    button { class: "set-field", r#type: "button",
                        onclick: move |_| notification_action.call(()),
                        {tr("app_update.notices_allow")}
                    }
                }
            }
            div { class: "set-update-status", id: "kavi-settings-update-store", role: "status",
                if let Some(label) = preference_label { {tr(label)} }
            }
            div { class: "set-update-status", role: "status",
                if let Some(label) = check_label { {tr(label)} }
                if view.recent { small { class: "set-update-detail", {tr("app_update.recent")} } }
                if let Some(seconds) = view.retry_wait_secs {
                    small { class: "set-update-detail",
                        {tr("app_update.retry_at_result")} ": " "{seconds.div_ceil(60)} " {tr("app_update.minutes")}
                    }
                }
            }
        }
    }
}
