//! Small native format and transfer modals; retained readers stay mounted and unchanged.

use crate::{book_loader::calibre::Choices, book_open::Actions, i18n::tr};
use dioxus::prelude::*;

/// App-owned selector, progress and retained-reader errors.
#[component]
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn Overlay(
    opening: Actions,
    loading: Signal<Option<(String, String)>>,
    error: Signal<Option<(String, String)>>,
) -> Element {
    let choices = (opening.formats)();
    if choices.is_some() || ((opening.retaining)() && (loading().is_some() || error().is_some())) {
        let label = if choices.is_some() {
            tr("calibre.choose_format")
        } else {
            tr("calibre.download")
        };
        let message = error().map(|(message, _)| message);
        // Keep the same modal lease while selection becomes transfer progress or an error.
        return rsx! {
            Modal { label, on_cancel: move |()| opening.cancel.call(()),
                if let Some(choices) = choices {
                    Selector { choices, opening }
                } else {
                    if let Some(message) = message { p { role: "alert", "{message}" } }
                    else { div { class: "spinner" } p { {tr("common.loading")} } {progress(opening)} }
                    div { class: "lib-delete-buttons",
                        button { class: "lib-delete-cancel", r#type: "button", autofocus: true,
                            "data-modal-cancel": "true", {tr("common.close")} }
                    }
                }
            }
        };
    }
    if loading().is_some() {
        return progress(opening);
    }
    rsx! {}
}

fn progress(opening: Actions) -> Element {
    let Some((received, total)) = (opening.progress)() else {
        return rsx! {};
    };
    rsx! {
        div { role: "status", style: "position:fixed;bottom:2rem;left:50%;transform:translateX(-50%);z-index:20001;color:var(--ui-fg);background:var(--sheet-bg);padding:.5rem 1rem;border-radius:.5rem;max-width:90%;",
            if let Some(total) = total.filter(|total| *total > 0) {
                progress { value: received, max: total, aria_label: tr("calibre.download") }
                span { " {(received.saturating_mul(100)/total).min(100)}%" }
            } else { span { "{received / 1024} KiB" } }
        }
    }
}

#[component]
fn Selector(choices: Choices, opening: Actions) -> Element {
    let mut selected =
        use_signal(|| {
            choices
                .previous
                .clone()
                .filter(|name| {
                    choices.record.formats.iter().any(|format| {
                        format.supported && format.url.is_some() && &format.name == name
                    })
                })
                .or_else(|| {
                    choices
                        .record
                        .formats
                        .iter()
                        .find(|format| format.supported && format.url.is_some())
                        .map(|format| format.name.clone())
                })
        });
    let missing = choices.previous.as_ref().is_some_and(|name| {
        !choices
            .record
            .formats
            .iter()
            .any(|format| format.supported && format.url.is_some() && &format.name == name)
    });
    let logical = choices.record.identity.locator().to_owned();
    rsx! {
        h2 { {tr("calibre.choose_format")} }
        p { "{choices.record.card.title}" }
        if missing { p { role: "alert", {tr("calibre.format_missing")} } }
        div { class: "set-seg", style: "display:flex;flex-wrap:wrap;justify-content:center;gap:.5rem;margin:.8rem 0;",
            for format in choices.record.formats.iter().filter(|format| format.supported && format.url.is_some()) {
                button {
                    class: if selected().as_deref() == Some(format.name.as_str()) { "seg on" } else { "seg" },
                    r#type: "button", aria_pressed: selected().as_deref() == Some(format.name.as_str()),
                    onclick: { let name = format.name.clone(); move |_| selected.set(Some(name.clone())) },
                    "{format.name.to_ascii_uppercase()}"
                }
            }
        }
        div { class: "lib-delete-buttons",
            button { class: "lib-delete-cancel", r#type: "button", autofocus: true,
                "data-modal-cancel": "true", {tr("lib.delete.cancel")} }
            button { class: "set-btn", r#type: "button", disabled: selected().is_none(),
                onclick: move |_| { if let Some(format) = selected() { opening.open_named.call((format!("{logical}/format/{format}"), choices.record.card.title.clone(), choices.record.card.authors.clone())); } },
                {tr("calibre.read")}
            }
        }
    }
}

#[component]
fn Modal(label: String, children: Element, on_cancel: EventHandler<()>) -> Element {
    let cancel = use_callback(move |()| on_cancel.call(()));
    let Some(lease) = crate::app::modal::use_dialog(crate::app::modal::Owner::Format) else {
        return rsx! {};
    };
    let id = lease.id();
    rsx! {
        dialog { id: "{id}", class: "lib-delete-dialog", aria_label: label,
            onmounted: move |_| lease.mount(cancel),
            {children}
        }
    }
}
