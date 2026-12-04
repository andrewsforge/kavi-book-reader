//! A native modal for one captured file, independent of storage ownership.

use crate::i18n::tr;
use dioxus::prelude::*;

/// Only presentation data crosses from the App-owned operation to its modal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dialog {
    pub title: Option<String>,
    pub path: String,
    pub warning: String,
    pub status: Option<String>,
    pub busy: bool,
    pub ready: bool,
    pub confirm: String,
    pub cancel: String,
    pub error: Option<String>,
}

/// Confirm or cancel before source mutation; busy/partial operations retain their owner.
#[component]
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn Confirmation(
    data: Dialog,
    on_confirm: EventHandler<()>,
    on_cancel: EventHandler<()>,
) -> Element {
    let busy = data.busy;
    let cancel = use_callback(move |()| {
        if !busy {
            on_cancel.call(());
        }
    });
    let Some(lease) = crate::app::modal::use_dialog(crate::app::modal::Owner::Deletion) else {
        return rsx! {};
    };
    let id = lease.id();
    let title_id = format!("{id}-title");
    let warning_id = format!("{id}-warning");
    rsx! {
        dialog {
            id: "{id}", class: "lib-delete-dialog",
            aria_labelledby: "{title_id}", aria_describedby: "{warning_id}",
            aria_busy: busy || !data.ready,
            onmounted: move |_| lease.mount(cancel),
            h2 { id: "{title_id}", {tr("lib.delete.title")} }
            p { id: "{warning_id}", "{data.warning}" }
            if let Some(title) = data.title { p { class: "lib-delete-path", "{title}" } }
            p { class: "lib-delete-path", "{data.path}" }
            if let Some(status) = data.status { p { role: "status", "{status}" } }
            if let Some(error) = data.error.as_deref() {
                p { class: "lib-delete-error", role: "alert", "{error}" }
            }
            div { class: "lib-delete-buttons",
                button {
                    class: "lib-delete-cancel", r#type: "button", disabled: busy, autofocus: true,
                    "data-modal-cancel": "true",
                    "{data.cancel}"
                }
                button {
                    class: "lib-delete-confirm", r#type: "button",
                    disabled: busy || !data.ready,
                    onclick: move |_| on_confirm.call(()),
                    "{data.confirm}"
                }
            }
        }
    }
}
