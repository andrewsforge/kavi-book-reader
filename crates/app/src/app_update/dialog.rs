//! The modal only renders validated facts and reports typed user actions.

use super::presentation::model::{Action, Button, Content, Frame};
use crate::{
    app::modal::{self, Owner},
    i18n::tr,
    styles,
};
use dioxus::prelude::*;

/// The same lease shows the offer, check result and accepted operation state.
#[component]
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) fn UpdateDialog(frame: Box<Frame>, on_action: EventHandler<Action>) -> Element {
    let dismiss = frame.dismiss.as_ref().map(|(_, action)| action.clone());
    let cancel = use_callback(move |()| {
        if let Some(action) = &dismiss {
            on_action.call(action.clone());
        }
    });
    let Some(lease) = modal::use_dialog(Owner::Update) else {
        return rsx! {};
    };
    let id = lease.id();
    let title_id = format!("{id}-title");
    let status_id = format!("{id}-status");
    let hint_id = format!("{id}-hint");
    let issue_id = format!("{id}-issue");
    let check_id = format!("{id}-check");
    let description = format!("{status_id} {check_id} {issue_id} {hint_id}");
    let status = match &frame.content {
        Content::Status { label, .. } => tr(label),
        Content::Notes(_) => String::new(),
    };
    let back_label = frame
        .dismiss
        .as_ref()
        .map_or("common.close", |(label, _)| *label);
    rsx! {
        style { {styles::app_update::CSS} }
        dialog {
            id: "{id}", class: "kavi-update-dialog", aria_labelledby: "{title_id}",
            aria_describedby: "{description}", onmounted: move |_| lease.mount(cancel),
            header { class: "kavi-update-header",
                div { class: "kavi-update-icon", "aria-hidden": "true",
                    svg { view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "1.8",
                        stroke_linecap: "round", stroke_linejoin: "round",
                        path { d: "M12 3v12m-5-5 5 5 5-5M4 16v4h16v-4" }
                    }
                }
                div {
                    h2 { id: "{title_id}", {tr(frame.title)} }
                    if let Some(version) = &frame.version { p { "{version}" } }
                }
            }
            div { class: "kavi-update-content",
                {facts(&frame)}
                p { id: "{status_id}", class: "kavi-update-status", role: "status", aria_atomic: "true", "{status}" }
                {body(&frame)}
                p { id: "{check_id}", class: "kavi-update-hint", aria_live: "polite", aria_atomic: "true",
                    if let Some((label, recent)) = frame.check_notice {
                        {tr(label)}
                        if recent { " " {tr("app_update.recent")} }
                    }
                }
                p { id: "{issue_id}", class: "kavi-update-status", role: "alert", {frame.issue.map(tr).unwrap_or_default()} }
                p { id: "{hint_id}", class: "kavi-update-hint", {frame.hint.map(tr).unwrap_or_default()} }
            }
            footer { class: "kavi-update-actions",
                button { r#type: "button", autofocus: true, "data-modal-cancel": "true",
                    disabled: frame.dismiss.is_none(), {tr(back_label)} }
                for button in frame.extra.clone().into_iter().chain(frame.primary_action.clone()) {
                    ActionButton { key: "{button.key()}", button, on_action }
                }
            }
        }
    }
}

#[component]
fn ActionButton(button: Button, on_action: EventHandler<Action>) -> Element {
    rsx! {
        button {
            r#type: "button", class: if button.primary { "kavi-update-primary" },
            onclick: move |_| on_action.call(button.action.clone()),
            {tr(button.label)}
        }
    }
}

fn facts(frame: &Frame) -> Element {
    if frame.installed.is_none() && frame.size.is_none() {
        return rsx! {};
    }
    rsx! {
        dl { class: "kavi-update-facts",
            if let Some(version) = &frame.installed {
                div { dt { {tr("app_update.installed_version")} } dd { "{version}" } }
            }
            if let Some(size) = frame.size {
                div {
                    dt { {tr("app_update.download_size")} }
                    dd { title: exact_size(size), aria_label: exact_size(size), {readable_size(size)} }
                }
            }
        }
    }
}

fn body(frame: &Frame) -> Element {
    match &frame.content {
        Content::Notes(notes) => rsx! {
            h3 { {tr("app_update.notes")} }
            p { class: "kavi-update-notes",
                if notes.is_empty() { {tr("app_update.no_notes")} } else { "{notes}" }
            }
        },
        Content::Status {
            label,
            progress,
            recent,
        } => rsx! {
            if *progress {
                if let Some((bytes, total)) = frame.progress_bytes.zip(frame.size) {
                    progress { aria_label: tr(label), value: "{bytes}", max: "{total}" }
                    p { class: "kavi-update-hint", "{readable_size(bytes)} / {readable_size(total)}" }
                } else {
                    progress { aria_label: tr(label) }
                }
            }
            if *recent { p { class: "kavi-update-hint", {tr("app_update.recent")} } }
        },
    }
}

fn exact_size(bytes: u64) -> String {
    format!("{bytes} {}", tr("app_update.bytes"))
}

fn readable_size(bytes: u64) -> String {
    const MIB: u64 = 1024 * 1024;
    if bytes < MIB {
        return exact_size(bytes);
    }
    let tenths = bytes.saturating_mul(10).saturating_add(MIB / 2) / MIB;
    format!("{}.{} {}", tenths / 10, tenths % 10, tr("app_update.mib"))
}
