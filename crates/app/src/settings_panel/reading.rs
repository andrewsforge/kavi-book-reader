//! Book-scoped reading controls; device controls remain in the parent panel.

use super::{ColorSelect, FontSelect};
use crate::{
    book_backdrop::{ReadingEdit as Edit, State},
    i18n::tr,
};
use dioxus::prelude::*;

/// Render applicable controls against the selected destination's effective values.
#[component]
pub(super) fn Reading(state: State, is_fixed: bool) -> Element {
    let s = state.editing();
    let editable = !state.editing_book() || state.ready();
    rsx! {
        fieldset { class: "backdrop-controls", disabled: !editable,
            if !is_fixed {
                div { class: "set-group", {tr("settings.group.display")} }
                div { class: "set-card",
                    div { class: "set-row",
                        span { class: "set-label", {tr("settings.format")} }
                        div { class: "set-ctl set-seg",
                            button { class: if s.paged { "seg" } else { "seg on" }, onclick: move |_| state.edit_reading(Edit::Paged(false)), {tr("settings.scroll")} }
                            button { class: if s.paged { "seg on" } else { "seg" }, onclick: move |_| state.edit_reading(Edit::Paged(true)), {tr("settings.paged")} }
                        }
                    }
                    if s.paged {
                        div { class: "set-row",
                            span { class: "set-label", {tr("settings.columns")} }
                            div { class: "set-ctl set-seg",
                                button { class: if s.two_col { "seg" } else { "seg on" }, onclick: move |_| state.edit_reading(Edit::TwoCol(false)), {tr("settings.one")} }
                                button { class: if s.two_col { "seg on" } else { "seg" }, onclick: move |_| state.edit_reading(Edit::TwoCol(true)), {tr("settings.two")} }
                            }
                        }
                    }
                }
            }
            div { class: "set-group", {tr("anim.title")} }
            div { class: "set-card", {super::anim_select::anim_select_row(state, s.page_anim, is_fixed)} }
            div { class: "set-group", {tr("settings.group.font_size")} }
            div { class: "set-card",
                if !is_fixed {
                    {slider(state, &tr("settings.size.body"), u16::from(s.size_body), 12, 40, "px", |v| Edit::SizeBody(u8::try_from(v).unwrap_or(19)))}
                    {slider(state, &tr("settings.size.heading"), s.scale_heading, 100, 220, "%", Edit::ScaleHeading)}
                    {slider(state, &tr("settings.size.verse"), s.scale_verse, 60, 160, "%", Edit::ScaleVerse)}
                    {slider(state, &tr("settings.size.note"), s.scale_note, 50, 130, "%", Edit::ScaleNote)}
                }
                {slider(state, &tr("settings.size.header"), s.header_scale, 80, 200, "%", Edit::HeaderScale)}
            }
            if !is_fixed {
                div { class: "set-group", {tr("settings.group.fonts")} }
                div { class: "set-card",
                    FontSelect { label: tr("settings.size.body"), value: s.font_body.clone(), on_pick: move |v| state.edit_reading(Edit::FontBody(v)) }
                    FontSelect { label: tr("settings.size.heading"), value: s.font_heading.clone(), on_pick: move |v| state.edit_reading(Edit::FontHeading(v)) }
                    FontSelect { label: tr("settings.size.verse"), value: s.font_verse.clone(), on_pick: move |v| state.edit_reading(Edit::FontVerse(v)) }
                    FontSelect { label: tr("settings.size.note"), value: s.font_note.clone(), on_pick: move |v| state.edit_reading(Edit::FontNote(v)) }
                    {slider(state, &tr("settings.line_height"), s.line_height, 70, 240, "×", Edit::LineHeight)}
                    {slider(state, &tr("settings.note_line_height"), s.note_line_height, 100, 240, "×", Edit::NoteLineHeight)}
                }
            }
            div { class: "set-group", {tr("settings.group.margins")} }
            div { class: "set-card",
                {slider(state, &tr("settings.margin.left"), s.margin_left, 0, 160, "", Edit::MarginLeft)}
                {slider(state, &tr("settings.margin.right"), s.margin_right, 0, 160, "", Edit::MarginRight)}
                {slider(state, &tr("settings.margin.top"), s.margin_top, 0, 160, "", Edit::MarginTop)}
                {slider(state, &tr("settings.margin.bottom"), s.margin_bottom, 0, 160, "", Edit::MarginBottom)}
                if !is_fixed { {slider(state, &tr("settings.margin.gutter"), s.gutter, 0, 160, "", Edit::Gutter)} }
            }
            div { class: "set-group", {tr("settings.group.colors")} }
            div { class: "set-card",
                ColorSelect { label: tr("settings.color.header"), value: s.header_color.clone(), on_pick: move |v| state.edit_reading(Edit::HeaderColor(v)) }
                if !is_fixed { ColorSelect { label: tr("settings.color.note"), value: s.note_color.clone(), on_pick: move |v| state.edit_reading(Edit::NoteColor(v)) } }
                ColorSelect { label: tr("settings.color.divider"), value: s.divider_color, on_pick: move |v| state.edit_reading(Edit::DividerColor(v)) }
            }
        }
    }
}

/// Bounded reading slider, sharing its destination with fonts, colors and toolbar actions.
#[allow(
    clippy::too_many_arguments,
    reason = "Explicit bounded slider configuration"
)]
fn slider(
    state: State,
    label: &str,
    value: u16,
    min: u16,
    max: u16,
    suffix: &str,
    edit: fn(u16) -> Edit,
) -> Element {
    let shown = if suffix == "×" {
        format!("{:.2}×", f64::from(value) / 100.0)
    } else {
        format!("{value}{suffix}")
    };
    rsx! {
        div { class: "set-row",
            span { class: "set-label", "{label}" }
            div { class: "set-ctl",
                button { class: "step-btn", disabled: value <= min, onclick: move |_| state.edit_reading(edit(value.saturating_sub(1).max(min))), "‹" }
                input { r#type: "range", "aria-label": "{label}", min: "{min}", max: "{max}", value: "{value}", oninput: move |e| {
                    if let Ok(v)=e.value().parse::<u16>() { state.edit_reading(edit(v.clamp(min,max))); }
                } }
                button { class: "step-btn", disabled: value >= max, onclick: move |_| state.edit_reading(edit(value.saturating_add(1).min(max))), "›" }
                span { class: "set-val", "{shown}" }
            }
        }
    }
}
