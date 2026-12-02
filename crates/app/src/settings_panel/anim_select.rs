//! Page turn animation selector for the settings panel.

use dioxus::prelude::*;

use crate::i18n::tr;
use crate::{
    book_backdrop::{ReadingEdit, State},
    settings::PageAnim,
};

/// Render the page turn animation mode selector row.
///
/// For fixed-layout (PDF) content the page-curl is unavailable, so the Page Flip
/// option is hidden (only Instant/Slide) and the row reflects the effective mode
/// (a stored `Curl` reads as `Slide` for a PDF — see [`PageAnim::for_fixed`]).
pub(super) fn anim_select_row(state: State, cur: PageAnim, is_fixed: bool) -> Element {
    // Reflect the effective mode: the page-curl is mobile-only and reflow-only, so
    // on desktop or for a PDF a stored Curl shows (and behaves) as Slide.
    let shown = if is_fixed {
        cur.for_platform().for_fixed()
    } else {
        cur.for_platform()
    };
    rsx! {
        div { class: "set-row",
            span { class: "set-label", {tr("anim.mode")} }
            div { class: "set-ctl",
                div { class: "set-seg",
                    button {
                        class: if shown == PageAnim::Instant { "seg on" } else { "seg" },
                        onclick: move |_| state.edit_reading(ReadingEdit::PageAnim(PageAnim::Instant)),
                        {tr("anim.mode.instant")}
                    }
                    button {
                        class: if shown == PageAnim::Slide { "seg on" } else { "seg" },
                        onclick: move |_| state.edit_reading(ReadingEdit::PageAnim(PageAnim::Slide)),
                        {tr("anim.mode.slide")}
                    }
                    if !is_fixed {
                        // Page Flip (curl) — mobile only (touch metaphor); hidden on desktop.
                        {
                            #[cfg(any(target_os = "android", target_os = "ios"))]
                            { rsx! {
                                button {
                                    class: if shown == PageAnim::Curl { "seg on" } else { "seg" },
                                    onclick: move |_| state.edit_reading(ReadingEdit::PageAnim(PageAnim::Curl)),
                                    {tr("anim.mode.curl")}
                                }
                            } }
                            #[cfg(not(any(target_os = "android", target_os = "ios")))]
                            { rsx! {} }
                        }
                    }
                }
            }
        }
    }
}
