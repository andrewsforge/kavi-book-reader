//! Existing PDF/reflow hook wiring and hook-free reader surfaces.

mod pdf;
mod reflow;
pub(super) mod source;

use dioxus::prelude::*;
use std::sync::Arc;

use super::library;
use crate::{
    book_loader, fonts, paginator, paginator_anim, paginator_bridge, settings, status_bar, toc,
};

/// App-owned reading and opening state; copying this bundle copies only handles.
#[derive(Clone, Copy)]
pub(super) struct Signals {
    pub loaded: Signal<book_loader::LoadedBook>,
    pub loading_book: Signal<Option<(String, String)>>,
    pub load_error: Signal<Option<(String, String)>>,
    pub pending_page: Signal<Option<u32>>,
    pub pending_scroll: Signal<Option<f64>>,
    pub pending_anchor: Signal<Option<String>>,
    pub pending_sig: Signal<Option<String>>,
    pub initial_position: Memo<Option<(u64, String)>>,
    pub toc_pages: Signal<toc::TocPages>,
    pub cur_pages: Signal<paginator_bridge::CurPages>,
    pub ready_page_source: Signal<Option<u64>>,
    pub fixed_page: Signal<u32>,
    pub fixed_page_count: Signal<Option<u32>>,
    pub pdf_find_open: Signal<bool>,
    pub pdf_meta_title: Signal<Option<String>>,
    pub pdf_meta_author: Signal<Option<String>>,
    pub pdf_has_text: Signal<bool>,
}

/// Install PDF, reflow and pagination hooks unconditionally in their original order.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) fn install(
    cfg: ReadSignal<settings::Settings>,
    signals: &Signals,
    shelves: &library::State,
) -> Signal<Option<(u64, bool)>> {
    pdf::install(cfg, signals, shelves);
    let mounted_reflow = reflow::install(cfg, signals);
    let loaded = signals.loaded;

    // Republish animation-only changes without reopening the current PDF.
    use_effect(move || {
        if !loaded().is_fixed() {
            return;
        }
        if let Ok(script) = paginator_anim::page_anim_script(cfg().page_anim.for_fixed()) {
            document::eval(&script);
        }
    });

    paginator_bridge::use_paginator_channels(
        cfg,
        signals.loaded,
        signals.cur_pages,
        signals.ready_page_source,
        signals.toc_pages,
        signals.fixed_page,
        signals.fixed_page_count,
    );
    mounted_reflow
}

/// Render the existing header, TOC and source/page hosts without a new component scope.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) fn view(
    s: &settings::Settings,
    book: &book_loader::LoadedBook,
    signals: &Signals,
    source: Memo<Element>,
    mut toc_open: Signal<bool>,
    display_title: &str,
) -> Element {
    let Signals {
        cur_pages,
        toc_pages,
        pdf_meta_author,
        ..
    } = *signals;
    let cur = cur_pages();
    let is_reflow = book.is_reflow();
    let is_fixed = book.is_fixed();
    let effective_paged = s.paged || is_fixed;
    let effective_two = s.two_col && is_reflow;
    let display_author = if is_fixed {
        pdf_meta_author()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| book.author.clone())
    } else {
        book.author.clone()
    };
    let book_toc = match book.content.as_ref() {
        Some(book_loader::BookContent::Reflow(reflow)) => Arc::clone(&reflow.toc),
        _ => Arc::default(),
    };
    let page_num = |key: &str| cur.get(key).copied().flatten();
    let header_left = page_num("left").map(|n| n.to_string()).unwrap_or_default();
    let header_right = match (
        page_num("right").or_else(|| page_num("left")),
        page_num("total"),
    ) {
        (Some(cur), Some(max)) => format!("{cur} / {max}"),
        (Some(cur), None) => format!("{cur} / —"),
        (None, _) => String::new(),
    };
    let current_chapter = if effective_paged && effective_two {
        let pages = toc_pages();
        page_num("right")
            .or_else(|| page_num("left"))
            .and_then(|rp| {
                book.toc()
                    .iter()
                    .filter_map(|e| {
                        pages
                            .get(&e.href)
                            .copied()
                            .flatten()
                            .filter(|p| *p <= rp)
                            .map(|p| (p, e.title.clone()))
                    })
                    .max_by_key(|(p, _)| *p)
                    .map(|(_, title)| title)
            })
            .unwrap_or_default()
    } else {
        String::new()
    };
    let on_close_toc = move |()| toc_open.set(false);
    let on_navigate = move |href: String| {
        if let Ok(script) = paginator::goto_script(&href) {
            document::eval(&script);
        }
        toc_open.set(false);
    };
    rsx! {
        div { class: "reader-header",
            "data-kavi-progress-mode": if effective_paged && effective_two { "spread" }
                else if effective_paged { "paged" } else { "scroll" },
            "data-kavi-source": match book.content.as_ref() {
                Some(book_loader::BookContent::Reflow(reflow)) => Some(reflow.source_id.to_string()),
                _ => None,
            },
            "data-kavi-left": page_num("left").map(|page| page.to_string()),
            "data-kavi-right": page_num("right").map(|page| page.to_string()),
            "data-kavi-total": page_num("total").map(|page| page.to_string()),
            {reading_progress(book, &cur, effective_paged)}
            if effective_paged && effective_two {
                div { class: "rh-half",
                    span { class: "rh-num rh-author", "{display_author}" }
                    span { class: "rh-inner", "{display_title}" }
                }
                div { class: "rh-half",
                    span { class: "rh-inner", "{current_chapter}" }
                    span { class: "rh-num", "{header_right}" {status_bar::status()} }
                }
            } else if effective_paged {
                if is_fixed { span { class: "rh-left", "{display_title}" } }
                else { span { class: "rh-left", "{header_left}" } }
                span { class: "rh-right", "{header_right}" {status_bar::status()} }
            } else {
                span { class: "rh-inner", "{display_title}" }
                span { class: "rh-right", {status_bar::status()} }
            }
        }
        toc::TocDrawer { open: toc_open(), toc: book_toc, pages: toc_pages(), on_close: on_close_toc, on_navigate }
        {source()}
    }
}

/// Render a keyed paint-only divider segment; source/mode changes discard browser state.
fn reading_progress(
    book: &book_loader::LoadedBook,
    cur: &paginator_bridge::CurPages,
    paged: bool,
) -> Element {
    let key = match book.content.as_ref() {
        Some(book_loader::BookContent::Reflow(reflow)) => {
            format!("progress-{}-{paged}", reflow.source_id)
        }
        _ => "fixed-progress".to_owned(),
    };
    let page = cur
        .get("right")
        .copied()
        .flatten()
        .or_else(|| cur.get("left").copied().flatten());
    let total = cur.get("total").copied().flatten();
    let fraction = match (page, total) {
        (Some(page), Some(total)) if total > 0 => {
            (f64::from(page) / f64::from(total)).clamp(0.0, 1.0)
        }
        _ => 0.0,
    };
    // Dioxus applies keys to dynamic fragments, not isolated static RSX nodes.
    rsx! { for key in [key] {
        span { key: "{key}", class: "rh-progress", "aria-hidden": "true",
            style: if paged { Some(format!("--reading-progress:{fraction};")) } else { None },
        }
    } }
}

/// Inline reader layout variables; keep geometry and font selection unchanged.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) fn settings_vars(s: &settings::Settings, bg_data: Option<&str>) -> String {
    let mut vars = format!(
        "--user-bg:{bg}; --user-bg-dark:{bg_dark}; --m-left:{ml}px; --m-right:{mr}px; --m-top:{mt}px; --m-bottom:{mb}px; \
         --gutter:{g}px; --font-body:{fb}; --font-heading:{fh}; --font-note:{fnote}; --font-verse:{fv}; \
         --scale-heading:{sh}; --scale-note:{sn}; --scale-verse:{sv}; --line-height:{lh}; --note-line-height:{nlh}; \
         --header-scale:{hs}; --header-color:{hc}; --note-color:{nc}; --divider-color:{dc};",
        bg = s.bg_color, bg_dark = s.bg_color_dark, ml = s.margin_left, mr = s.margin_right, mt = s.margin_top, mb = s.margin_bottom,
        g = s.gutter, lh = f64::from(s.line_height) / 100.0, nlh = f64::from(s.note_line_height) / 100.0,
        hs = f64::from(s.header_scale) / 100.0, fb = fonts::stack(&s.font_body), fh = fonts::stack(&s.font_heading),
        fnote = fonts::stack(&s.font_note), fv = fonts::stack(&s.font_verse), sh = s.scale_heading,
        sn = s.scale_note, sv = s.scale_verse, hc = s.header_color, nc = s.note_color, dc = s.divider_color,
    );
    // Explicit none clears a previous image in the desktop inline-style diff.
    if let Some(url) = bg_data {
        vars.push_str(" --bg-img: url('");
        vars.push_str(url);
        vars.push_str("'); --bg-img-mirror: url('");
        vars.push_str(url);
        vars.push_str("/m');");
    } else {
        vars.push_str(" --bg-img: none; --bg-img-mirror: none;");
    }
    vars
}
