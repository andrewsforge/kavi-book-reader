//! Existing reflow mode and restore hooks, installed in the App scope.
use super::Signals;
use crate::{book_loader, paginator, paginator_anim, paginator_bridge, settings};
use dioxus::prelude::*;

#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) fn install(
    cfg: ReadSignal<settings::Settings>,
    signals: &Signals,
) -> Signal<Option<(u64, bool)>> {
    let Signals {
        loaded,
        mut pending_page,
        pending_scroll,
        mut pending_anchor,
        mut pending_sig,
        initial_position,
        ..
    } = *signals;
    let mut last_reflow_path = use_signal(|| Option::<String>::None);
    let mounted_reflow = use_signal(|| None::<(u64, bool)>);
    use_effect(move || {
        let c = cfg();
        let on = c.paged;
        let px = i32::from(c.size_body);
        let two = c.two_col;
        let page_anim = c.page_anim.for_platform();
        let loaded_book = loaded();
        let is_reflow = loaded_book.is_reflow();
        if !is_reflow || !c.reading_mode_ready() {
            return;
        }
        let Some(book_loader::BookContent::Reflow(reflow)) = loaded_book.content.as_ref() else {
            return;
        };
        // Keep saved restore intent until the matching source has mounted.
        let mounted = mounted_reflow();
        #[cfg(all(debug_assertions, feature = "trace_logs"))]
        tracing::trace!(source = reflow.source_id, ?mounted, page = ?pending_page.peek(), "Reflow mount restore");
        if mounted != Some((reflow.source_id, on))
            || initial_position().is_none_or(|(source, _)| source != reflow.source_id)
        {
            return;
        }
        // A new book must not inherit the previous book's retained JS locator.
        let new_book = *last_reflow_path.peek() != loaded_book.path;
        if new_book {
            last_reflow_path.set(loaded_book.path);
        }
        document::eval(paginator::PAGINATOR_JS);
        document::eval(paginator_anim::PAGINATOR_ANIM_JS);
        document::eval(paginator_anim::gesture::GESTURE_JS);
        document::eval(paginator_anim::slide::SLIDE_JS);
        #[cfg(target_os = "android")]
        document::eval(paginator_anim::curl::CURL_JS);
        if let Ok(script) = paginator_anim::page_anim_script(page_anim) {
            document::eval(&script);
        }
        if on {
            // Restore intent lives on the page host, so native delivery cannot race a cache hit.
            document::eval(&format!(
                "window.kaviRelayout && window.kaviRelayout({px}, {}, false)",
                two && is_reflow,
            ));
            pending_page.set(None);
            pending_anchor.set(None);
            pending_sig.set(None);
        } else if let Some(book_loader::BookContent::Reflow(reflow)) = loaded_book.content.as_ref()
        {
            let pend_s = *pending_scroll.peek();
            match (pend_s, new_book) {
                (Some(y), _) => paginator_bridge::restore_scroll(
                    loaded,
                    cfg,
                    pending_scroll,
                    reflow.source_id,
                    Some(y),
                ),
                (None, true) => paginator_bridge::restore_scroll(
                    loaded,
                    cfg,
                    pending_scroll,
                    reflow.source_id,
                    Some(0.0),
                ),
                (None, false) => {
                    paginator_bridge::restore_scroll(
                        loaded,
                        cfg,
                        pending_scroll,
                        reflow.source_id,
                        None,
                    );
                }
            }
        }
    });
    mounted_reflow
}
