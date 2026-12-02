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
    use_drop(|| {
        document::eval("window.KaviDeletionBack?.setActive(false);");
    });
    let busy = data.busy;
    rsx! {
        dialog {
            id: "kavi-delete-dialog", class: "lib-delete-dialog",
            aria_labelledby: "kavi-delete-title", aria_describedby: "kavi-delete-warning",
            aria_busy: busy || !data.ready,
            onmounted: move |_| {
                document::eval("const dialog=document.getElementById('kavi-delete-dialog');if(dialog&&!dialog.open){dialog.addEventListener('cancel',event=>event.preventDefault());dialog.showModal();dialog.querySelector('.lib-delete-cancel')?.focus();window.KaviDeletionBack?.setActive(true);}");
            },
            oncancel: move |event| { event.prevent_default(); if !busy { on_cancel.call(()); } },
            h2 { id: "kavi-delete-title", {tr("lib.delete.title")} }
            p { id: "kavi-delete-warning", "{data.warning}" }
            if let Some(title) = data.title { p { class: "lib-delete-path", "{title}" } }
            p { class: "lib-delete-path", "{data.path}" }
            if let Some(status) = data.status { p { role: "status", "{status}" } }
            if let Some(error) = data.error.as_deref() {
                p { class: "lib-delete-error", role: "alert", "{error}" }
            }
            div { class: "lib-delete-buttons",
                button {
                    class: "lib-delete-cancel", r#type: "button", disabled: busy,
                    onclick: move |_| on_cancel.call(()),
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
