//! Native consumer of the fixed-document open and first-render operations.
//!
//! Both steps are owned one-shot operations observed through `Eval::join`; their
//! outcomes are `Ok`/`Err`/`Cancelled` (open) and `Rendered`/`Cancelled`/`Error`
//! (first render). The loaded document identity (`Arc<[u8]>` of the PDF bytes) is
//! compared after every wait and before any signal, history or library write, so a
//! stale failure of a replaced opening is cancellation, never an error shown for the
//! document that is current now.

use std::sync::Arc;

use dioxus::prelude::*;

use crate::book_loader::LoadedBook;
use crate::pdf_reader::errors::{OpenOutcome, RenderOutcome};
use crate::{history, i18n, library, paginator_anim, pdf_reader};

/// Signals written by the open consumer, owned by the app root.
#[derive(Clone, Copy)]
pub struct Signals {
    /// Live effective preferences, read only after the asynchronous open completes.
    pub settings: ReadSignal<crate::settings::Settings>,
    pub loaded: Signal<LoadedBook>,
    pub load_error: Signal<Option<(String, String)>>,
    pub fixed_page: Signal<u32>,
    pub fixed_page_count: Signal<Option<u32>>,
    pub pdf_find_open: Signal<bool>,
    pub pdf_meta_title: Signal<Option<String>>,
    pub pdf_meta_author: Signal<Option<String>>,
    pub pdf_has_text: Signal<bool>,
    pub lib_books: Signal<Vec<library::BookEntry>>,
    pub lib_recent: Signal<Vec<library::BookEntry>>,
}

/// Inputs captured when the fixed document became the loaded book.
pub struct Request {
    pub path: String,
    pub url: String,
    pub bytes: Arc<[u8]>,
    pub requested_page: u32,
}

ebook_engine::traceable_const! {
/// Debug-only trace of an open/render step; compiled out of release and feature-off builds.
#[allow(unused_variables, reason = "release builds compile the trace away")]
fn trace_step(step: &str, detail: &str) {
    #[cfg(all(debug_assertions, feature = "trace_logs"))]
    tracing::debug!(step, detail, "pdf open");
}
}

/// True while the captured document is still the loaded one.
fn is_current(loaded: Signal<LoadedBook>, bytes: &Arc<[u8]>) -> bool {
    loaded
        .peek()
        .fixed_bytes()
        .is_some_and(|live| Arc::ptr_eq(&live, bytes))
}

/// Open the document, render its first page and record the successful open.
///
/// Runs on the local executor (`Eval` is `!Send`). Every await is followed by an
/// identity check; a replaced document ends the operation silently.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all, fields(path = %request.path))
)]
pub fn spawn_open(request: Request, mut signals: Signals) {
    let view = consume_context::<crate::book_pdf_view::State>();
    spawn(async move {
        let Request {
            path,
            url,
            bytes,
            requested_page,
        } = request;
        let Some((source, mode)) = load_view(view, signals.loaded, &path, &bytes).await else {
            return;
        };
        let Ok(script) = pdf_reader::bridge::open_script(&url, mode) else {
            return;
        };
        let opened = document::eval(&script).join::<serde_json::Value>().await;
        if !is_current(signals.loaded, &bytes) {
            trace_step("open", "document replaced during open");
            return;
        }
        let outcome = match opened {
            Ok(value) => pdf_reader::errors::parse_open(value),
            Err(error) => {
                trace_step("open", &format!("channel failed: {error}"));
                OpenOutcome::Err {
                    kind: pdf_reader::errors::OpenErrorKind::Unknown,
                }
            }
        };
        let (total, title, author, has_text, document_seq) = match outcome {
            OpenOutcome::Ok {
                page_count,
                title,
                author,
                has_text,
                document_seq,
            } => (page_count, title, author, has_text, document_seq),
            OpenOutcome::Err { kind } => {
                view.open_failed(&path, source);
                trace_step("open", &format!("failed: {kind:?}"));
                signals.load_error.set(Some((
                    i18n::tr(pdf_reader::errors::error_i18n_key(kind)),
                    path,
                )));
                return;
            }
            OpenOutcome::Cancelled => {
                trace_step("open", "cancelled by a newer open");
                return;
            }
        };
        document::eval(pdf_reader::bridge::install_contract_script());
        if let Ok(script) =
            paginator_anim::page_anim_script(signals.settings.read().page_anim.for_fixed())
        {
            document::eval(&script);
        }
        apply_metadata(signals, title.as_deref(), author.as_deref(), has_text);
        let page = pdf_reader::bridge::normalize_page(requested_page, Some(total));
        let rendered = document::eval(&pdf_reader::bridge::first_render_script(page, document_seq))
            .join::<serde_json::Value>()
            .await;
        if !is_current(signals.loaded, &bytes) {
            trace_step("render", "document replaced during first render");
            return;
        }
        let page = match rendered.map(pdf_reader::errors::parse_render) {
            Ok(RenderOutcome::Rendered { page }) => page,
            Ok(RenderOutcome::Cancelled) => {
                trace_step("render", "cancelled");
                return;
            }
            Ok(RenderOutcome::Error(error)) => {
                view.open_failed(&path, source);
                trace_step("render", &format!("failed: {error}"));
                signals
                    .load_error
                    .set(Some((i18n::tr("error.pdf_unknown"), path)));
                return;
            }
            Err(error) => {
                view.open_failed(&path, source);
                trace_step("render", &format!("channel failed: {error}"));
                signals
                    .load_error
                    .set(Some((i18n::tr("error.pdf_unknown"), path)));
                return;
            }
        };
        // The fixed PDF opened AND rendered its first page without error: only now
        // mark it "last opened" (history + the library-cache "Read" shelf), so a PDF
        // that fails to open/render is never auto-reopened into the same failure.
        signals.fixed_page_count.set(Some(total));
        signals.fixed_page.set(page);
        view.attach(&path, source, document_seq);
        record_open(signals, &path);
        enrich(signals, path, url, bytes, title, author);
    });
}

fn record_open(mut signals: Signals, path: &str) {
    let card = history::calibre::touch(&signals.loaded.peek());
    library::touch_last_open(path);
    if let Some(card) = card {
        signals
            .lib_recent
            .with_mut(|entries| history::calibre::update_recent(entries, card));
    }
}

fn apply_metadata(mut signals: Signals, title: Option<&str>, author: Option<&str>, has_text: bool) {
    signals.pdf_meta_title.set(title.map(str::to_owned));
    signals.pdf_meta_author.set(author.map(str::to_owned));
    signals.pdf_has_text.set(has_text);
    if !has_text {
        signals.pdf_find_open.set(false);
        document::eval(
            "window.__kaviPdfText&&window.__kaviPdfText.disable&&window.__kaviPdfText.disable();",
        );
    }
}

#[allow(
    clippy::future_not_send,
    reason = "App-owned Dioxus signals stay on the local UI executor; only the disk lookup enters spawn_blocking"
)]
async fn load_view(
    view: crate::book_pdf_view::State,
    loaded: Signal<LoadedBook>,
    path: &str,
    bytes: &Arc<[u8]>,
) -> Option<(history::writer::Source, history::pdf_view::Mode)> {
    let source = history::writer::source(&loaded.peek())?;
    let key = path.to_owned(); // The blocking addressed lookup owns its key.
    let preference = tokio::task::spawn_blocking(move || history::pdf_view::load(&key))
        .await
        .map_err(|e| e.to_string())
        .and_then(|result| result);
    if !is_current(loaded, bytes) {
        return None;
    }
    let mode = preference.as_ref().copied().unwrap_or_default();
    view.accept(path.to_owned(), source, &preference);
    Some((source, mode))
}

/// Library enrichment for the opened document; writes only while it is still loaded.
fn enrich(
    mut signals: Signals,
    path: String,
    url: String,
    bytes: Arc<[u8]>,
    title: Option<String>,
    author: Option<String>,
) {
    spawn(async move {
        let Some(entry) = library::cache_get_any(&path) else {
            return;
        };
        if entry.pdf_enriched {
            return;
        }
        let enrich = pdf_reader::lib_enrich::enrich_url(&url).await;
        if !is_current(signals.loaded, &bytes) {
            return;
        }
        let title = enrich
            .as_ref()
            .and_then(|data| data.title.as_deref())
            .or(title.as_deref());
        let author = enrich
            .as_ref()
            .and_then(|data| data.author.as_deref())
            .or(author.as_deref());
        let cover = enrich.as_ref().and_then(|data| data.cover_url.as_deref());
        let Some(entry) = library::cache_pdf_enrichment(&path, title, author, cover) else {
            return;
        };
        let replace = |list: &mut Vec<library::BookEntry>| {
            if let Some(slot) = list
                .iter_mut()
                .find(|item| item.path.as_str() == entry.path.as_str())
            {
                *slot = entry.clone();
            }
        };
        signals.lib_books.with_mut(replace);
        signals.lib_recent.with_mut(replace);
    });
}
