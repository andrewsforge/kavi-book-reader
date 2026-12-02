//! Pagination channel registration, page reporting, and reading-position persistence.

mod fixed_turn;
mod navigation;
mod rust_layout;
mod scroll;
mod scroll_images;
pub use scroll_images::{hosts as scroll_image_hosts, Hosts as ScrollImageHosts};

pub use scroll::restore_scroll;

use dioxus::prelude::*;

use crate::book_loader::LoadedBook;
use crate::settings::Settings;
use crate::{history, paginator, pdf_reader, toc};

/// Current-spread page numbers from the webview (`left`/`right`/`total` + telemetry).
pub type CurPages = std::collections::BTreeMap<String, Option<u32>>;

/// All pagination channels in one hook (called from `App` once).
/// Reader visibility is acknowledged only by ready reports from the active reflow source.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
#[allow(
    clippy::too_many_lines,
    reason = "linear channel registration, one block per channel"
)]
pub fn use_paginator_channels(
    cfg: ReadSignal<Settings>,
    loaded: Signal<LoadedBook>,
    mut cur_pages: Signal<CurPages>,
    mut ready_page_source: Signal<Option<u64>>,
    mut toc_pages: Signal<toc::TocPages>,
    mut fixed_page: Signal<u32>,
    fixed_page_count: Signal<Option<u32>>,
) {
    // The serial Rust worker owns the pagination of every reflow book. Every
    // book/mode transition invalidates its previous request.
    let mut layout_sig = use_signal(|| None::<String>);
    let rust_queue = rust_layout::use_worker(cfg, loaded, layout_sig);
    navigation::use_lookup(loaded, cfg, rust_queue);
    #[cfg(feature = "perf_metrics")]
    crate::perf_metrics::use_browser();
    let rust_paginate = move |force| rust_layout::rust_paginate(cfg, loaded, rust_queue, force);

    use_effect(move || {
        let _ = (cfg.read(), loaded.read());
        rust_paginate(false);
    });

    // Scroll mode: event-driven scrollY stream → serial background history writer.
    let _scroll_pos_resource = scroll::use_scroll_persistence(loaded, cfg);

    // Fixed-layout presentation readiness (WebView visual-state callback adapter).
    let _visual_state_resource = pdf_reader::visual_state::use_visual_state(loaded);

    // Fixed-layout turn acknowledgement: {turn, target} in, correlated
    // applied/rejected/cancelled reply out (see paginator_bridge::fixed_turn).
    let _fixed_turn_resource = fixed_turn::use_fixed_turn(loaded, fixed_page, fixed_page_count);

    // Stream of the current spread's page numbers for the header. Restarted on
    // mode/font-size/column change, so the numbers are recomputed together with pagination.
    let _cur_pages_resource = use_resource(move || async move {
        let c = cfg();
        let on = c.paged;
        let _ = (c.size_body, c.two_col); // dependency: numbers are recomputed on font-size/column change
        let book = loaded();
        // Addressed preferences must be ready before reporting or saving a new source.
        if !c.reading_mode_ready() {
            cur_pages.set(CurPages::new());
            return;
        }
        if book.is_fixed() {
            if !toc_pages.peek().is_empty() {
                toc_pages.set(toc::TocPages::new());
            }
            let total = fixed_page_count();
            let page = pdf_reader::bridge::normalize_page(fixed_page(), total);
            if page != fixed_page() {
                fixed_page.set(page);
            }
            if total.is_some() {
                document::eval(&pdf_reader::bridge::goto_script(page));
            }
            let mut pages = CurPages::new();
            pages.insert("left".to_owned(), Some(page));
            pages.insert("right".to_owned(), None);
            pages.insert("total".to_owned(), total);
            if pages != *cur_pages.peek() {
                cur_pages.set(pages);
                // A pending PDF open has no accepted page count yet. Never persist
                // its temporary page value over a saved cold-start destination.
                if total.is_some() {
                    if let (Some(path), Some(source)) =
                        (book.path.as_deref(), history::writer::source(&book))
                    {
                        history::save_page(path, source, page);
                    }
                }
            }
            return;
        }
        if !on || !book.is_reflow() {
            if !toc_pages.peek().is_empty() {
                toc_pages.set(toc::TocPages::new());
            }
            ready_page_source.set(None);
            cur_pages.set(CurPages::new());
            return;
        }
        let Some(crate::book_loader::BookContent::Reflow(reflow)) = book.content.as_ref() else {
            return;
        };
        let source_id = reflow.source_id;
        if ready_page_source
            .peek()
            .is_some_and(|previous| previous != source_id)
            && !toc_pages.peek().is_empty()
        {
            toc_pages.set(toc::TocPages::new());
        }
        let source_marker = format!("kavi-source:{source_id}");
        let path = book.path.clone();
        let mut eval = document::eval(&paginator::current_pages_script());
        while let Ok(json) = eval.recv::<String>().await {
            if json.is_empty() {
                break;
            }
            #[cfg(all(debug_assertions, feature = "trace_logs"))]
            tracing::trace!(%json, "cur_pages");
            #[cfg(all(debug_assertions, feature = "trace_logs"))]
            if let Some(request) = json.strip_prefix("unit_inspection ") {
                crate::font_metrics::inspection::start(cfg, loaded, request);
                continue;
            }
            if let Some(request) = json.strip_prefix("rust_layout ") {
                if let Some((generation, epoch)) = request.split_once(':') {
                    if let (Ok(generation), Ok(epoch)) =
                        (generation.parse::<u64>(), epoch.parse::<u64>())
                    {
                        rust_layout::relayout(cfg, loaded, rust_queue, generation, epoch);
                    }
                }
                continue;
            }
            // String diagnostic fields (dbg) are dropped before typing.
            let Ok(mut val) = serde_json::from_str::<serde_json::Value>(&json) else {
                continue;
            };
            let current_source = match loaded.peek().content.as_ref() {
                Some(crate::book_loader::BookContent::Reflow(reflow)) => Some(reflow.source_id),
                _ => None,
            };
            if current_source != Some(source_id)
                || val.get("source").and_then(serde_json::Value::as_str)
                    != Some(source_marker.as_str())
            {
                continue;
            }
            let layout_waiting = val
                .get("layout_waiting")
                .and_then(serde_json::Value::as_bool)
                == Some(true);
            // Pull the content anchor (string) out before the numeric-only retain (P-017);
            // keep it only if it carries enough text to be a useful locator.
            let anchor = val
                .get("anchor")
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned)
                .filter(|a| a.chars().count() >= 16);
            let page_sig = val
                .get("sig")
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned);
            let toc_update = val
                .as_object_mut()
                .and_then(|object| object.remove("toc"))
                .and_then(|value| serde_json::from_value::<toc::TocPages>(value).ok());
            let toc_reset = val.get("toc_reset").and_then(serde_json::Value::as_bool) == Some(true);
            if let Some(sig) = page_sig.as_ref() {
                layout_sig.set(Some(sig.clone()));
            }
            if let Some(o) = val.as_object_mut() {
                o.retain(|_, v| v.is_null() || v.is_u64());
            }
            if let Ok(pages) = serde_json::from_value::<CurPages>(val) {
                if !cfg.peek().paged {
                    continue;
                }
                if toc_reset || toc_update.as_ref().is_some_and(|delta| !delta.is_empty()) {
                    toc_pages.with_mut(|pages| {
                        if toc_reset {
                            pages.clear();
                        }
                        if let Some(delta) = toc_update {
                            pages.extend(delta);
                        }
                    });
                }
                if layout_waiting {
                    continue;
                }
                #[cfg(feature = "perf_metrics")]
                crate::perf_metrics::record(crate::perf_metrics::Event::Pages {
                    source: source_id,
                    left: pages.get("left").copied().flatten(),
                    right: pages.get("right").copied().flatten(),
                    total: pages.get("total").copied().flatten(),
                    over: pages.get("over").copied().flatten(),
                    slack: pages.get("slack").copied().flatten(),
                });
                let left = pages.get("left").copied().flatten();
                if pages != *cur_pages.peek() {
                    cur_pages.set(pages);
                }
                if *ready_page_source.peek() != Some(source_id) {
                    ready_page_source.set(Some(source_id));
                }
                // Ready acknowledgements must persist even when the displayed number is unchanged.
                if let (Some(path), Some(left)) = (path.as_deref(), left) {
                    // The native body anchor is kept before the signature is verified at
                    // EOF; an empty signature never grants a numeric restore.
                    match (anchor, page_sig.or_else(|| layout_sig.peek().clone())) {
                        (None, None) => history::save_page(path, ("reflow", source_id), left),
                        (anchor, sig) => history::save_page_anchor(
                            path,
                            ("reflow", source_id),
                            left,
                            anchor,
                            ebook_engine::linebreak::LAYOUT_VERSION,
                            sig.unwrap_or_default(),
                        ),
                    }
                    #[cfg(all(debug_assertions, feature = "trace_logs"))]
                    tracing::trace!(source_id, page = left, "Ready reading position enqueued");
                }
            }
        }
    });
}
