//! Current-book-only PDF fit control, separate from the backdrop editing scope.

use crate::{book_pdf_view::State, history::pdf_view::Mode, i18n::tr};
use dioxus::prelude::*;

/// Render a keyboard-accessible pair of explicit PDF view choices.
#[component]
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) fn PdfView() -> Element {
    let state = use_context::<State>();
    let mode = state.mode();
    rsx! {
        div { class: "set-group", {tr("pdf_view.title")} }
        div { class: "set-card",
            div { class: "set-row",
                span { class: "set-label", {tr("pdf_view.fit")} }
                div { class: "set-ctl set-seg",
                    button { id: "pdf-fit-full", class: if mode == Some(Mode::FullPage) { "seg on" } else { "seg" },
                        disabled: mode.is_none(), "aria-pressed": mode == Some(Mode::FullPage),
                        onclick: move |_| state.edit(Mode::FullPage), {tr("pdf_view.full")} }
                    button { id: "pdf-fit-content", class: if mode == Some(Mode::FitContent) { "seg on" } else { "seg" },
                        disabled: mode.is_none(), "aria-pressed": mode == Some(Mode::FitContent),
                        onclick: move |_| state.edit(Mode::FitContent), {tr("pdf_view.content")} }
                }
            }
            div { class: "backdrop-help", role: "status",
                {tr(if state.unavailable() { "pdf_view.unavailable" }
                    else if state.failed() { "pdf_view.load_failed" }
                    else if mode.is_none() { "pdf_view.loading" } else { "pdf_view.hint" })}
                if state.failed() && !state.unavailable() {
                    button { class: "set-btn", onclick: move |_| state.retry(), {tr("pdf_view.retry")} }
                }
            }
        }
    }
}
