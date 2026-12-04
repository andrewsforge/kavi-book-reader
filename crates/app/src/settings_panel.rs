//! The advanced layout settings screen: all [`Settings`] parameters.
//!
//! Reading controls use the captured book/global scope. Device controls write
//! shared defaults; the caller computes one effective reader preference snapshot.
//!
//! Visually — a bottom sheet (mobile-first) / center modal (desktop) in the
//! Liquid-glass style: translucent glass, inset group cards, iOS segments.
//! The inner `.sheet-scroll` layer scrolls, not the glass container —
//! otherwise `WebKit` repaints and re-blurs the whole sheet on every frame.

use dioxus::prelude::*;

use crate::i18n::tr;
use crate::settings::Settings;

mod anim_select;
mod backdrop;
mod color_select;
#[cfg(target_os = "android")]
mod dir_select;
mod font_select;
mod libraries;
mod pdf_view;
mod reading;
#[cfg(target_os = "android")]
mod updates;
use color_select::ColorSelect;
use font_select::FontSelect;

/// Settings panel over the reader (dim overlay + glass sheet/modal).
#[component]
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(crate) fn SettingsPanel(
    cfg: Signal<Settings>,
    backdrop: crate::book_backdrop::State,
    on_close: EventHandler<()>,
    is_fixed: bool,
) -> Element {
    let s = cfg();
    #[cfg(target_os = "android")]
    let update_controls = rsx! { updates::Updates {} };
    #[cfg(not(target_os = "android"))]
    let update_controls = rsx! {};

    rsx! {
        div { class: "menu-shade", onclick: move |_| on_close.call(()) }
        div { class: "settings-sheet",
            crate::overlay_dismiss::Handle { panel: crate::overlay_dismiss::Panel::Settings, on_close }
            div { class: "set-head",
                span { class: "set-title", {tr("settings.title")} }
                button { class: "set-reset", onclick: move |_| crate::settings::reading_mode::reset(cfg), {tr("settings.reset")} }
                button { class: "set-done", onclick: move |_| on_close.call(()), {tr("settings.done")} }
            }
            div { class: "sheet-scroll",
                {update_controls}
                if is_fixed { pdf_view::PdfView {} }
                backdrop::Backdrop { state: backdrop }
                reading::Reading { state: backdrop, is_fixed }
                div { class: "set-group", {tr("settings.global_controls")} }

                div { class: "set-card",
                    div { class: "set-row",
                        span { class: "set-label", {tr("settings.ui_theme")} }
                        div { class: "set-ctl",
                            div { class: "set-seg",
                                button { class: if s.ui_dark { "seg" } else { "seg on" }, onclick: move |_| cfg.with_mut(|c| c.ui_dark = false), {tr("settings.light")} }
                                button { class: if s.ui_dark { "seg on" } else { "seg" }, onclick: move |_| cfg.with_mut(|c| c.ui_dark = true), {tr("settings.dark")} }
                            }
                        }
                    }
                    // Screen orientation — mobile only (desktop doesn't rotate the window).
                    {orientation_row(cfg, s.orientation)}
                    // Language selector (Auto / Russian / English).
                    {language_row(cfg, s.language.as_deref())}
                    // Screen-off timeout (1–30 min) — mobile only.
                    {
                        #[cfg(any(target_os = "android", target_os = "ios"))]
                        { slider_row(cfg, &tr("settings.screen_timeout"), s.screen_timeout, 1, 30, &tr("settings.unit.min"), |c, v| c.screen_timeout = v) }
                        #[cfg(not(any(target_os = "android", target_os = "ios")))]
                        { rsx! {} }
                    }
                }

                // Libraries (P-010): desktop — a multi-list with backends;
                // Android — the former single-folder section until a separate plan.
                {platform_libraries(cfg, &s)}
            }
        }
    }
}

/// Libraries section — cross-platform (T-007): a multi-list,
/// long tap (Properties/Delete), Folder/SMB addition on all OSes.
fn platform_libraries(cfg: Signal<Settings>, s: &Settings) -> Element {
    libraries::libraries_section(cfg, &s.libraries)
}

/// Orientation row (Portrait/Landscape/Auto) — Android/iOS only: the desktop
/// window has no physical orientation, so the row isn't rendered there.
#[cfg(any(target_os = "android", target_os = "ios"))]
fn orientation_row(mut cfg: Signal<Settings>, cur: crate::settings::Orientation) -> Element {
    use crate::settings::Orientation;
    rsx! {
        div { class: "set-row",
            span { class: "set-label", {tr("settings.orientation")} }
            div { class: "set-ctl",
                div { class: "set-seg",
                    button { class: if cur == Orientation::Portrait { "seg on" } else { "seg" },
                        onclick: move |_| cfg.with_mut(|c| c.orientation = Orientation::Portrait), {tr("settings.orient.portrait")} }
                    button { class: if cur == Orientation::Landscape { "seg on" } else { "seg" },
                        onclick: move |_| cfg.with_mut(|c| c.orientation = Orientation::Landscape), {tr("settings.orient.landscape")} }
                    button { class: if cur == Orientation::Auto { "seg on" } else { "seg" },
                        onclick: move |_| cfg.with_mut(|c| c.orientation = Orientation::Auto), {tr("settings.orient.auto")} }
                }
            }
        }
    }
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
#[allow(clippy::missing_const_for_fn)] // signature shared with the mobile branch
fn orientation_row(_cfg: Signal<Settings>, _cur: crate::settings::Orientation) -> Element {
    rsx! {}
}

/// Language selector row (Auto / Russian / English) in our segmented style.
/// "Auto" clears the forced code (`None`) so the OS language is auto-detected;
/// the actual `set_locale` happens reactively from the language effect in `main`.
fn language_row(mut cfg: Signal<Settings>, cur: Option<&str>) -> Element {
    let active = cur.unwrap_or("auto");
    rsx! {
        div { class: "set-row",
            span { class: "set-label", {tr("settings.language")} }
            div { class: "set-ctl",
                div { class: "set-seg",
                    button { class: if active == "auto" { "seg on" } else { "seg" },
                        onclick: move |_| { crate::i18n::apply(None); cfg.with_mut(|c| c.language = None); },
                        {tr("settings.language.auto")} }
                    button { class: if active == "ru" { "seg on" } else { "seg" },
                        onclick: move |_| { crate::i18n::apply(Some("ru")); cfg.with_mut(|c| c.language = Some("ru".to_owned())); },
                        {tr("settings.language.ru")} }
                    button { class: if active == "en" { "seg on" } else { "seg" },
                        onclick: move |_| { crate::i18n::apply(Some("en")); cfg.with_mut(|c| c.language = Some("en".to_owned())); },
                        {tr("settings.language.en")} }
                }
            }
        }
    }
}

/// A slider row with fine-tuning `‹`/`›` buttons (step 1 — the minimal increment)
/// that writes the value through `apply` into `cfg`. `suffix` is the unit in the
/// value label ("%", "px", or empty).
#[allow(
    clippy::too_many_arguments,
    reason = "flat slider: all row parameters are explicit"
)]
#[cfg(any(target_os = "android", target_os = "ios"))]
fn slider_row(
    mut cfg: Signal<Settings>,
    label: &str,
    value: u16,
    min: u16,
    max: u16,
    suffix: &str,
    apply: fn(&mut Settings, u16),
) -> Element {
    rsx! {
        div { class: "set-row",
            span { class: "set-label", "{label}" }
            div { class: "set-ctl",
                button { class: "step-btn", disabled: value <= min,
                    onclick: move |_| { let v = value.saturating_sub(1).max(min); cfg.with_mut(|c| apply(c, v)); }, "‹" }
                input { r#type: "range", min: "{min}", max: "{max}", value: "{value}",
                    oninput: move |e| { if let Ok(v) = e.value().parse::<u16>() { cfg.with_mut(|c| apply(c, v)); } } }
                button { class: "step-btn", disabled: value >= max,
                    onclick: move |_| { let v = (value + 1).min(max); cfg.with_mut(|c| apply(c, v)); }, "›" }
                span { class: "set-val", "{value}{suffix}" }
            }
        }
    }
}
