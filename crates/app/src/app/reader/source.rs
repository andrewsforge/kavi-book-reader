//! Source/page hosts retained across header and overlay updates in the App scope.

use dioxus::prelude::*;
use std::sync::Arc;

use super::Signals;
use crate::{
    book_loader::{BookContent, LoadedBook},
    settings,
};

/// Keep one shared semantic document and its static `VNode` for the current source.
fn use_scroll_document(
    loaded: Signal<LoadedBook>,
    cfg: ReadSignal<settings::Settings>,
    mut load_error: Signal<Option<(String, String)>>,
    mut mounted_reflow: Signal<Option<(u64, bool)>>,
) -> Memo<Element> {
    let mut ready = use_signal(|| None::<(u64, Arc<str>)>);
    // The App owns one weak cancellation target; the worker retains the actual source.
    let previous = use_hook(|| {
        std::rc::Rc::new(std::cell::RefCell::new(
            None::<std::sync::Weak<crate::book_loader::ReflowBook>>,
        ))
    });
    let cleanup = std::rc::Rc::clone(&previous);
    use_drop(move || {
        if let Some(source) = cleanup.borrow().as_ref().and_then(std::sync::Weak::upgrade) {
            source.cancel_scroll_html();
        }
    });
    use_effect(move || {
        let book = loaded();
        let incoming = match book.content.as_ref() {
            Some(BookContent::Reflow(value)) => Some(value),
            _ => None,
        };
        if let Some(old) = previous
            .borrow()
            .as_ref()
            .and_then(std::sync::Weak::upgrade)
        {
            if incoming.is_none_or(|source| source.source_id != old.source_id) {
                old.cancel_scroll_html();
            }
        }
        *previous.borrow_mut() = incoming.map(Arc::downgrade);
        let Some(BookContent::Reflow(reflow)) = book.content.as_ref() else {
            ready.set(None);
            return;
        };
        if ready
            .peek()
            .as_ref()
            .is_some_and(|(source, _)| *source != reflow.source_id)
        {
            ready.set(None);
        }
        if cfg().paged || !cfg.read().reading_mode_ready() {
            return;
        }
        let source = reflow.source_id;
        if let Some(html) = reflow.cached_scroll_html() {
            if ready
                .peek()
                .as_ref()
                .is_none_or(|(current, _)| *current != source)
            {
                ready.set(Some((source, Arc::clone(html))));
            }
            return;
        }
        if !reflow.claim_scroll_html() {
            return;
        }
        // The App-owned task awaits the existing bounded preparation worker even across mode changes.
        let captured = Arc::clone(reflow);
        spawn(async move {
            let result = crate::book_open::scroll_html(Arc::clone(&captured)).await;
            let current = loaded.peek();
            let same = matches!(current.content.as_ref(),Some(BookContent::Reflow(value)) if value.source_id==source);
            match result {
                Ok(Some(html)) if same => {
                    drop(current);
                    ready.set(Some((source, html)));
                }
                Ok(None) => {
                    captured.release_scroll_html();
                    if same {
                        let path = book.path.unwrap_or_default();
                        drop(current);
                        load_error.set(Some((crate::i18n::tr("error.open_failed"), path)));
                    }
                }
                Ok(Some(_)) => {}
                Err(error) => {
                    captured.release_scroll_html();
                    #[cfg(all(debug_assertions, feature = "trace_logs"))]
                    tracing::warn!(?error, source, "Scroll materialization failed");
                    if same {
                        let path = book.path.unwrap_or_default();
                        drop(current);
                        load_error.set(Some((error.message(), path)));
                    }
                }
            }
        });
    });
    use_memo(move || {
        let value = ready();
        let book = loaded.read();
        let Some(BookContent::Reflow(reflow)) = book.content.as_ref() else {
            return rsx! {};
        };
        let Some((source, html)) = value.filter(|(source, _)| *source == reflow.source_id) else {
            return rsx! {};
        };
        // A shallow VNode clone reuses this attribute across font/header/mode updates.
        rsx! { div { key:"source-{source}",class:"page",style:"font-size:inherit;",dangerous_inner_html:"{html}",onmounted:move |_| mounted_reflow.set(Some((source,false))) } }
    })
}

/// Rebuild the source `VNode` only when its source or declarative mount inputs change.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(in crate::app) fn use_source(
    cfg: ReadSignal<settings::Settings>,
    signals: &Signals,
    mut mounted_reflow: Signal<Option<(u64, bool)>>,
) -> Memo<Element> {
    let layout = use_memo(move || {
        let s = cfg.read();
        (s.paged, s.size_body, s.two_col, s.reading_mode_ready())
    });
    let Signals {
        loaded,
        ready_page_source,
        initial_position,
        load_error,
        ..
    } = *signals;
    let scroll_document = use_scroll_document(loaded, cfg, load_error, mounted_reflow);
    use_memo(move || {
        let book = loaded.read();
        let (paged, size_body, two_col, ready) = layout();
        let Some(BookContent::Reflow(reflow)) = book.content.as_ref() else {
            return if book.is_fixed() {
                rsx! { div { id: "kavi-pages", "data-kavi-content": "fixed" } }
            } else {
                rsx! {}
            };
        };
        if !ready {
            return rsx! {};
        }
        let source_id = reflow.source_id;
        // VNode clones share Dioxus's Rc<VNodeInner>; ordinary renders reuse this text.
        if paged {
            rsx! {
                // The page host owns layout identity, opening intent and header readiness.
                div { key:"pages-{source_id}", id: "kavi-pages", style: "font-size: {size_body}px;",
                    onmounted: move |_| mounted_reflow.set(Some((source_id, true))),
                    "data-kavi-source": "{source_id}",
                    "data-kavi-opening": "{source_id}",
                    "data-kavi-header-ready": "{ready_page_source() == Some(source_id)}",
                    "data-kavi-size": "{size_body}", "data-kavi-two": "{two_col}",
                    "data-kavi-restore": initial_position().map(|(_, json)| json).unwrap_or_default(),
                }
            }
        } else {
            rsx! {
                div { class: "viewport",style:"font-size:{size_body}px;",
                    {scroll_document()}
                }
            }
        }
    })
}
