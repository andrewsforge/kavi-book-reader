//! Scroll-mode position persistence and restoration for reflow books.
//!
//! Reception is event-driven (every `scroll` event reports `"<source_id>:<y>"`);
//! accepted values join the same ordered history writer as page updates.
//! Restoration is a one-shot owned operation whose result is observed via
//! `Eval::join`; native `pending_scroll` is cleared only on its acknowledgement.

use dioxus::prelude::*;

use crate::book_loader::{BookContent, LoadedBook};
use crate::settings::Settings;
use crate::{history, paginator};

/// Outcome of the one-shot scroll restore operation.
#[derive(serde::Deserialize)]
struct RestoreOutcome {
    #[cfg(any(
        feature = "perf_metrics",
        all(debug_assertions, feature = "trace_logs")
    ))]
    #[serde(default)]
    target: Option<f64>,
    #[serde(default)]
    applied: Option<f64>,
    #[cfg(any(
        feature = "perf_metrics",
        all(debug_assertions, feature = "trace_logs")
    ))]
    #[serde(default)]
    superseded: bool,
    #[cfg(all(debug_assertions, feature = "trace_logs"))]
    #[serde(default)]
    error: Option<String>,
}

/// Debug-only trace of a restore outcome; compiled out of release and feature-off builds.
#[cfg(all(debug_assertions, feature = "trace_logs"))]
fn trace_outcome(source: u64, requested: Option<f64>, target: Option<f64>, outcome: &str) {
    tracing::trace!(source, ?requested, ?target, outcome, "scroll restore");
}

/// Source identity of the currently loaded reflow book, if any.
fn source_id(book: &LoadedBook) -> Option<u64> {
    match book.content.as_ref() {
        Some(BookContent::Reflow(reflow)) => Some(reflow.source_id),
        _ => None,
    }
}

/// Accept current-source scroll reports into the shared history writer.
/// Queued values survive channel cancellation under their captured origin.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) fn use_scroll_persistence(
    loaded: Signal<LoadedBook>,
    cfg: ReadSignal<Settings>,
) -> Resource<()> {
    use_resource(move || async move {
        let on = cfg().paged;
        let book = loaded();
        let (Some(path), Some(sid)) = (book.path.clone(), source_id(&book)) else {
            return;
        };
        if on || !book.is_reflow() {
            return;
        }
        let mut eval = document::eval(&paginator::scroll_pos_script(sid));
        while let Ok(msg) = eval.recv::<String>().await {
            if msg.is_empty() {
                break;
            }
            let Some((origin, y)) = msg.split_once(':') else {
                continue;
            };
            if origin != sid.to_string()
                || source_id(&loaded.peek()) != Some(sid)
                || cfg.peek().paged
            {
                continue;
            }
            let Ok(y) = y.parse::<f64>() else {
                continue;
            };
            if y.is_finite() && y >= 0.0 {
                history::save_scroll(&path, ("reflow", sid), y);
            }
        }
    })
}

/// Restore the saved scroll offset (or reset to the top for a new book) once the
/// matching scroll root is mounted and its fonts/images have settled.
///
/// `pending_scroll` is cleared only when this operation reports `applied`; a
/// superseded or failed restore leaves the saved offset untouched.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn restore_scroll(
    loaded: Signal<LoadedBook>,
    cfg: ReadSignal<Settings>,
    mut pending_scroll: Signal<Option<f64>>,
    source: u64,
    y: Option<f64>,
) {
    spawn(async move {
        #[cfg(feature = "perf_metrics")]
        let started = std::time::Instant::now();
        if source_id(&loaded.peek()) != Some(source) || cfg.peek().paged {
            return;
        }
        let script = paginator::scroll_restore_script(source, y);
        let result = document::eval(&script).join::<RestoreOutcome>().await;
        #[cfg(any(
            feature = "perf_metrics",
            all(debug_assertions, feature = "trace_logs")
        ))]
        let target = result.as_ref().ok().and_then(|row| row.target).or(y);
        #[cfg(feature = "perf_metrics")]
        crate::perf_metrics::record(crate::perf_metrics::Event::ScrollRestore {
            source,
            target,
            applied: result.as_ref().ok().and_then(|row| row.applied),
            superseded: result.as_ref().is_ok_and(|row| row.superseded)
                || source_id(&loaded.peek()) != Some(source)
                || cfg.peek().paged,
            consumed: matches!(
                &result,
                Ok(RestoreOutcome {
                    applied: Some(_),
                    ..
                })
            ) && source_id(&loaded.peek()) == Some(source)
                && !cfg.peek().paged
                && pending_scroll.peek().is_some_and(|pending| {
                    y.is_some_and(|target| (pending - target).abs() < f64::EPSILON)
                }),
            duration_us: started.elapsed().as_micros(),
            accepted: matches!(
                &result,
                Ok(RestoreOutcome {
                    applied: Some(_),
                    ..
                })
            ) && source_id(&loaded.peek()) == Some(source)
                && !cfg.peek().paged,
        });
        // The book may have changed while waiting; only the same source consumes the intent.
        if source_id(&loaded.peek()) != Some(source) || cfg.peek().paged {
            return;
        }
        // A failed or superseded acknowledgement deliberately retains the pending intent.
        if matches!(
            &result,
            Ok(RestoreOutcome {
                applied: Some(_),
                ..
            })
        ) && pending_scroll
            .peek()
            .is_some_and(|p| y.is_some_and(|y| (p - y).abs() < f64::EPSILON))
        {
            pending_scroll.set(None);
        }
        #[cfg(all(debug_assertions, feature = "trace_logs"))]
        {
            let outcome = match result {
                Ok(RestoreOutcome {
                    applied: Some(applied),
                    ..
                }) => format!("applied at {applied}"),
                Ok(RestoreOutcome {
                    superseded: true, ..
                }) => "superseded".to_owned(),
                Ok(RestoreOutcome { error, .. }) => {
                    format!("failed: {}", error.unwrap_or_default())
                }
                Err(error) => format!("channel failed: {error}"),
            };
            trace_outcome(source, y, target, &outcome);
        }
    });
}
