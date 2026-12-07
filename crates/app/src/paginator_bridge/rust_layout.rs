//! One serial owner for the progressive native pagination of every reflow book
//! and its measurement channel.
//!
//! A newer request/epoch or unmount cancels the current operation. The calculator
//! parks between measurements and presentation requests and is joined before the
//! next calculation starts.

mod computation;
mod request;
mod session;

use crate::book_loader::{BookContent, LoadedBook};
use crate::settings::Settings;
use dioxus::prelude::*;
pub(super) use request::LayoutQueue;
use request::Request;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Outcome {
    SnapshotRejected,
    Superseded,
    Cancelled,
    Failed,
}

/// Register the existing serial owner; obsolete calculations stop before new work starts.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) fn use_worker(
    cfg: ReadSignal<Settings>,
    loaded: Signal<LoadedBook>,
    layout_sig: Signal<Option<String>>,
) -> Signal<LayoutQueue> {
    let mut queue = use_signal(LayoutQueue::default);
    use_future(move || async move {
        let mut requests = queue.peek().sender.subscribe();
        loop {
            let request = requests.borrow_and_update().clone();
            if let Some(request) = request {
                queue.write().running = Some(request.generation);
                let mut slot = session::CacheSlot::default();
                let outcome = if request.is_current(cfg, loaded, queue) {
                    session::run(&request, cfg, loaded, queue, layout_sig, &mut slot).await
                } else {
                    Outcome::Cancelled
                };
                queue.write().running = None;
                #[cfg(all(debug_assertions, feature = "trace_logs"))]
                tracing::trace!(
                    generation = request.generation,
                    ?outcome,
                    "Rust layout outcome"
                );
                #[cfg(feature = "perf_metrics")]
                crate::perf_metrics::record(crate::perf_metrics::Event::LayoutOutcome {
                    generation: request.generation,
                    outcome: match outcome {
                        Outcome::Superseded => "superseded",
                        Outcome::Cancelled => "cancelled",
                        Outcome::Failed => "failed",
                        Outcome::SnapshotRejected => "snapshot_rejected",
                    },
                });
                // The accepted write finishes before the next request starts.
                if let Some(write) = slot.write.take() {
                    match crate::pagination_cache::finish(write).await {
                        #[cfg(all(debug_assertions, feature = "trace_logs"))]
                        Ok(bytes) => tracing::trace!(
                            generation = request.generation,
                            bytes,
                            "Pagination cache write completed"
                        ),
                        #[cfg(not(all(debug_assertions, feature = "trace_logs")))]
                        Ok(_) => {}
                        Err(error) => trace_failure(
                            request.generation,
                            "Pagination cache write failed",
                            &error,
                        ),
                    }
                }
                match outcome {
                    Outcome::Cancelled => {}
                    Outcome::Superseded => {
                        if queue.peek().requested_epoch.is_some()
                            && request.is_current(cfg, loaded, queue)
                        {
                            requests.mark_changed();
                        }
                    }
                    Outcome::Failed | Outcome::SnapshotRejected => {
                        if request.is_current(cfg, loaded, queue) {
                            let generation = request.generation;
                            let labels = serde_json::json!({"failed":crate::i18n::tr("reader.layout_failed"),"retry":crate::i18n::tr("reader.layout_retry")});
                            document::eval(&format!("if(window.__kaviRustRequest==='{generation}' && window.__kaviPag){{window.__kaviPag.rustTicket=null;if(window.kaviLayoutFailed)window.kaviLayoutFailed('{generation}',{labels});}}"));
                        }
                    }
                }
            }
            if !requests.has_changed().unwrap_or(false) && requests.changed().await.is_err() {
                break;
            }
        }
    });
    queue
}

/// Replace the queued request and invalidate earlier deliveries, including on book close.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) fn rust_paginate(
    cfg: ReadSignal<Settings>,
    loaded: Signal<LoadedBook>,
    mut queue: Signal<LayoutQueue>,
    force: bool,
) {
    let settings = cfg.peek();
    let book = loaded.peek();
    let doc = match &book.content {
        Some(BookContent::Reflow(reflow)) if settings.paged && settings.reading_mode_ready() => {
            Some(std::sync::Arc::clone(reflow))
        }
        _ => None,
    };
    let source_id = match &book.content {
        Some(BookContent::Reflow(book)) => book.source_id,
        _ => 0,
    };
    let mut jobs = queue.write();
    if !force && jobs.generation > 0 {
        let latest = jobs.sender.borrow();
        if latest.as_ref().map_or_else(
            || doc.is_none(),
            |request| request.matches(&settings, &book),
        ) {
            return;
        }
    }
    jobs.generation += 1;
    jobs.catalogue = std::sync::Arc::default();
    // Queries and the calculator share only this generation's compact ranges.
    let catalogue = std::sync::Arc::clone(&jobs.catalogue);
    jobs.requested_epoch = None;
    let generation = jobs.generation;
    let sender = jobs.sender.clone();
    drop(jobs);
    let request = doc.map(|doc| Request {
        catalogue,
        generation,
        source_id,
        settings: settings.clone(),
        path: book.path.clone(),
        cache_path: book.pagination_key(),
        mtime: book.mtime,
        size: book.size,
        doc: std::sync::Arc::clone(&doc.doc),
        reflow: doc,
    });
    drop(book);
    drop(settings);
    #[cfg(all(debug_assertions, feature = "trace_logs"))]
    tracing::trace!(
        generation,
        active = request.is_some(),
        "Rust layout requested"
    );
    sender.send_replace(request);
    document::eval(&format!("window.__kaviRustRequest='{generation}';window.dispatchEvent(new Event('kavi:rust-request'));"));
}

/// Wake the serial owner for a real invalidation, retaining the latest requested epoch.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) fn relayout(
    cfg: ReadSignal<Settings>,
    loaded: Signal<LoadedBook>,
    mut queue: Signal<LayoutQueue>,
    generation: u64,
    epoch: u64,
) {
    if queue.peek().generation != generation {
        return;
    }
    if queue.peek().running == Some(generation) {
        let mut jobs = queue.write();
        if jobs.requested_epoch.is_none_or(|previous| epoch > previous) {
            jobs.requested_epoch = Some(epoch);
            jobs.sender.send_modify(|_| {});
        }
    } else {
        rust_paginate(cfg, loaded, queue, true);
    }
}

ebook_engine::traceable_const! {
#[allow(unused_variables, reason = "release builds compile the trace away")]
pub(super) fn trace_failure(generation: u64, step: &str, error: &str) {
    #[cfg(all(debug_assertions, feature = "trace_logs"))]
    tracing::trace!(generation, error, "{step}");
}
}

fn supersession(
    request: &Request,
    cfg: ReadSignal<Settings>,
    loaded: Signal<LoadedBook>,
    queue: Signal<LayoutQueue>,
) -> Outcome {
    if request.is_current(cfg, loaded, queue) {
        Outcome::Superseded
    } else {
        Outcome::Cancelled
    }
}
