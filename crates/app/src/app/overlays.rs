//! Hook-free reader controls, search and settings overlays.

mod rotation;

use dioxus::prelude::*;

use super::reader;
use crate::{
    book_loader, book_open, book_search, i18n, pdf_reader, settings, settings_panel, welcome,
};

/// Overlay visibility and close/resume state retained in the App scope.
#[derive(Clone, Copy)]
pub(super) struct Signals {
    pub toc_open: Signal<bool>,
    pub menu_open: Signal<bool>,
    pub settings_open: Signal<bool>,
    pub lib_open: Signal<bool>,
    pub resume_attempt: Signal<bool>,
    pub closing_book: Signal<bool>,
    pub save_warning: Signal<bool>,
}

/// Render existing controls without installing hooks or remounting the reader.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) fn view(
    (cfg, backdrop): (Signal<settings::Settings>, crate::book_backdrop::State),
    s: &settings::Settings,
    book: &book_loader::LoadedBook,
    signals: &reader::Signals,
    overlays: Signals,
    opening: book_open::Actions,
    display: (bool, &str),
) -> Element {
    let (show_welcome, display_title) = display;
    let Signals {
        mut toc_open,
        mut menu_open,
        mut settings_open,
        mut lib_open,
        save_warning,
        ..
    } = overlays;
    let signals = *signals;
    let reader::Signals {
        mut pdf_find_open,
        fixed_page,
        fixed_page_count,
        pdf_has_text,
        ..
    } = signals;
    let is_fixed = book.is_fixed();
    let is_reflow = book.is_reflow();
    let effective_paged = s.paged || is_fixed;
    let fixed_has_text = pdf_has_text();
    let has_toc = !book.toc().is_empty();
    rsx! {
        {notices(save_warning, !show_welcome && is_fixed && !fixed_has_text)}
        if !show_welcome {
            div { class: "tap-center", onclick: move |_| {
                if super::modal::allows_input(super::modal::input_epoch()) { menu_open.set(!menu_open()); }
            } }
        }
        if !show_welcome && is_fixed && fixed_has_text && pdf_find_open() {
            pdf_reader::find_bar::PdfFindBar { open: pdf_find_open, fixed_page, fixed_page_count }
        }
        if !show_welcome && menu_open() {
            div { class: "menu-shade", onclick: move |_| {
                if super::modal::allows_input(super::modal::input_epoch()) { menu_open.set(false); }
            } }
            div { class: "menu-sheet",
                div { class: "menu-title", "{display_title}" }
                div { style: "font-size:.78rem;text-align:center;color:var(--ui-muted);", {i18n::tr(if backdrop.editing_book() { "book_backdrop.book" } else { "book_backdrop.global" })} }
                div { class: "menu-row",
                    if has_toc {
                        button { title: i18n::tr("menu.toc"),
                            onclick: move |_| {
                                if !super::modal::allows_input(super::modal::input_epoch()) { return; }
                                toc_open.set(true); menu_open.set(false);
                            }, "📑" }
                    }
                    if !show_welcome && book_search::eligible(book) {
                        button { title: i18n::tr("book_search.title"),
                            onclick: move |_| {
                                if !super::modal::allows_input(super::modal::input_epoch()) { return; }
                                menu_open.set(false); book_search::open();
                            }, "🔍" }
                    }
                    if is_fixed && fixed_has_text {
                        button { title: i18n::tr("search.button"),
                            onclick: move |_| {
                                if !super::modal::allows_input(super::modal::input_epoch()) { return; }
                                pdf_find_open.set(true); menu_open.set(false);
                            }, "🔍" }
                    }
                    if is_reflow { {mode_buttons(backdrop, menu_open)} }
                    if effective_paged { {page_buttons()} }
                    if is_reflow { {font_buttons(backdrop)} }
                    {rotation::button()}
                    button { title: i18n::tr("menu.settings"),
                        onclick: move |_| {
                            if !super::modal::allows_input(super::modal::input_epoch()) { return; }
                            settings_open.set(true); menu_open.set(false);
                        }, "⚙" }
                    button { title: i18n::tr("menu.libraries"),
                        onclick: move |_| {
                            if !super::modal::allows_input(super::modal::input_epoch()) { return; }
                            lib_open.set(true); menu_open.set(false);
                        },
                        svg { class: "menu-ico-svg", view_box: "0 0 24 24", width: "24", height: "24",
                            g { fill: "currentColor",
                                rect { x: "3", y: "4", width: "3.4", height: "16", rx: ".7" }
                                rect { x: "8", y: "4", width: "3.4", height: "16", rx: ".7" }
                                rect { x: "13.2", y: "4.4", width: "3.4", height: "16", rx: ".7", transform: "rotate(12 14.9 12.4)" }
                                rect { x: "2", y: "20.4", width: "20", height: "1.8", rx: ".9" }
                            }
                        }
                    }
                    if !show_welcome && book.content.is_some() { {close_button(&signals, overlays, opening)} }
                }
            }
        }
        if settings_open() {
            settings_panel::SettingsPanel { cfg, backdrop, on_close: move |()| settings_open.set(false), is_fixed }
        }
    }
}

fn page_buttons() -> Element {
    rsx! {
        button { title: i18n::tr("menu.prev"), onclick: move |_| {
            let epoch = super::modal::input_epoch();
            if super::modal::allows_input(epoch) { document::eval(&format!("window.kaviRequestTurn?.('prev',{epoch})")); }
        }, "◄" }
        button { title: i18n::tr("menu.next"), onclick: move |_| {
            let epoch = super::modal::input_epoch();
            if super::modal::allows_input(epoch) { document::eval(&format!("window.kaviRequestTurn?.('next',{epoch})")); }
        }, "►" }
    }
}

fn close_button(
    signals: &reader::Signals,
    overlays: Signals,
    opening: book_open::Actions,
) -> Element {
    // The callback retains signal handles after this render borrow ends.
    let signals = *signals;
    rsx! {
        button { title: i18n::tr("menu.close_book"),
            onclick: move |_| {
                if super::modal::allows_input(super::modal::input_epoch()) { close_book(&signals, overlays, opening); }
            },
            svg { class: "menu-ico-svg", view_box: "0 0 24 24", width: "24", height: "24",
                g { fill: "none", stroke: "currentColor", stroke_width: "1.8", stroke_linecap: "round", stroke_linejoin: "round",
                    path { d: "M6.2 4.7h8.3a3.3 3.3 0 0 1 3.3 3.3v11.3H9.2a3 3 0 0 1-3-3V4.7z" }
                    path { d: "M9.3 4.7v14.6" }
                    path { d: "M12 9h2.2" }
                    circle { cx: "17.2", cy: "6.8", r: "3.1" }
                    path { d: "M16.1 5.7l2.2 2.2M18.3 5.7l-2.2 2.2" }
                }
            }
        }
    }
}

/// Mode controls describe and mutate the selected editing destination, not a different effective book mode.
fn mode_buttons(state: crate::book_backdrop::State, mut menu: Signal<bool>) -> Element {
    let editing = state.editing();
    let editable = !state.editing_book() || state.ready();
    rsx! {
        button {
            disabled: !editable,
            title: if editing.paged { i18n::tr("menu.scroll") } else { i18n::tr("menu.paged") },
            onclick: move |_| {
                if !super::modal::allows_input(super::modal::input_epoch()) { return; }
                state.edit_reading(crate::book_backdrop::ReadingEdit::Paged(!state.editing().paged)); menu.set(false);
            },
            if editing.paged { "📜" } else { "📖" }
        }
        if editing.paged {
            button {
                disabled: !editable,
                title: if editing.two_col { i18n::tr("menu.one_page") } else { i18n::tr("menu.spread") },
                onclick: move |_| {
                    if !super::modal::allows_input(super::modal::input_epoch()) { return; }
                    state.edit_reading(crate::book_backdrop::ReadingEdit::TwoCol(!state.editing().two_col)); menu.set(false);
                },
                if editing.two_col { "1" } else { "2" }
            }
        }
    }
}

/// Typography shortcuts use the same book/global destination as the settings panel.
fn font_buttons(state: crate::book_backdrop::State) -> Element {
    let editable = !state.editing_book() || state.ready();
    rsx! {
        button { disabled: !editable, title: i18n::tr("menu.font_smaller"), onclick: move |_| {
            if super::modal::allows_input(super::modal::input_epoch()) { state.edit_reading(crate::book_backdrop::ReadingEdit::SizeBody(state.editing().size_body.saturating_sub(1).max(12))); }
        }, "A−" }
        button { disabled: !editable, title: i18n::tr("menu.font_larger"), onclick: move |_| {
            if super::modal::allows_input(super::modal::input_epoch()) { state.edit_reading(crate::book_backdrop::ReadingEdit::SizeBody(state.editing().size_body.saturating_add(1).min(40))); }
        }, "A+" }
    }
}

fn close_book(signals: &reader::Signals, overlays: Signals, opening: book_open::Actions) {
    let Signals {
        mut toc_open,
        mut menu_open,
        mut settings_open,
        mut lib_open,
        mut resume_attempt,
        closing_book,
        ..
    } = overlays;
    let reader::Signals {
        mut loaded,
        mut loading_book,
        mut load_error,
        mut pending_page,
        mut pending_scroll,
        mut pdf_find_open,
        mut fixed_page,
        mut fixed_page_count,
        mut pdf_meta_title,
        mut pdf_meta_author,
        mut pdf_has_text,
        ..
    } = *signals;
    let cancel_open = opening.cancel;
    welcome::resume::close(
        loaded,
        closing_book,
        Callback::new(move |()| {
            resume_attempt.set(false);
            cancel_open.call(());
            pdf_reader::source::clear_current();
            loaded.set(book_loader::placeholder());
            loading_book.set(None);
            load_error.set(None);
            toc_open.set(false);
            menu_open.set(false);
            settings_open.set(false);
            lib_open.set(false);
            pdf_find_open.set(false);
            fixed_page.set(1);
            fixed_page_count.set(None);
            pdf_meta_title.set(None);
            pdf_meta_author.set(None);
            pdf_has_text.set(true);
            pending_page.set(None);
            pending_scroll.set(None);
        }),
    );
}

/// Existing save and text-availability notices, without a new component scope.
fn notices(mut save_warning: Signal<bool>, no_text: bool) -> Element {
    rsx! {
        if save_warning() {
            div {
                role: "status",
                style: "position:fixed;top:2.5rem;left:50%;transform:translateX(-50%);z-index:20000;max-width:calc(100% - 2rem);width:max-content;box-sizing:border-box;display:flex;align-items:center;gap:.7rem;padding:.6rem .8rem;border-radius:.5rem;background:var(--sheet-bg);color:var(--ui-fg);border:1px solid var(--sheet-border);",
                span { {i18n::tr("persistence.save_failed")} }
                button { style: "flex-shrink:0;", onclick: move |_| save_warning.set(false),
                    {i18n::tr("welcome.ok")} }
            }
        }
        if no_text {
            div {
                style: "position:fixed;left:50%;top:2.35rem;transform:translateX(-50%);z-index:6;padding:.4rem .7rem;border-radius:999px;background:var(--sheet-bg);color:var(--ui-muted);border:1px solid var(--sheet-border);font-size:.92rem;box-shadow:0 .35rem 1rem rgba(0,0,0,.18);",
                {i18n::tr("pdf.no_text_notice")}
            }
        }
    }
}
