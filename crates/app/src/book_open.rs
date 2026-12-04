//! Owned book opening with a responsive foreground deadline and welcome state.

mod errors;
pub mod network;
mod pdf;
mod worker;

use crate::book_loader::{self, LoadedBook, PreparedBook};
use crate::library::BookEntry;
use dioxus::core::Task;
use dioxus::prelude::*;
use tokio::sync::watch;
use worker::{Failure, Owner};

pub use worker::{scroll_html, ScrollFailure};

/// Existing reader signals published only by the currently selected opening request.
#[derive(Clone, Copy)]
pub struct Signals {
    /// Current configuration, including libraries not persisted after a storage error.
    pub settings: Signal<crate::settings::Settings>,
    pub loaded: Signal<LoadedBook>,
    pub loading: Signal<Option<(String, String)>>,
    pub error: Signal<Option<(String, String)>>,
    pub page: Signal<Option<u32>>,
    /// Current PDF values are cleared synchronously before publishing a different book.
    pub fixed_page: Signal<u32>,
    /// None until the current PDF's first rendered page has been accepted.
    pub fixed_page_count: Signal<Option<u32>>,
    pub scroll: Signal<Option<f64>>,
    pub anchor: Signal<Option<String>>,
    pub signature: Signal<Option<String>>,
    pub library_open: Signal<bool>,
    pub books: Signal<Vec<BookEntry>>,
    pub recent: Signal<Vec<BookEntry>>,
    /// The exact path currently fenced by the App-owned deletion operation.
    pub deleting: Signal<Option<String>>,
    /// Suppress only the deletion-owned source-clear transition's Recent reload.
    pub skip_recent_refresh: Signal<bool>,
}

/// Actions shared by library opening, startup, error dismissal and returning home.
#[derive(Clone, Copy, PartialEq)]
pub struct Actions {
    pub open: Callback<String>,
    /// Metadata captions for shelf selections, kept separate from durable book identity.
    pub open_named: Callback<(String, String, String)>,
    pub cancel: Callback<()>,
    /// Invalidate and synchronously drop a matching publisher without closing the library.
    pub cancel_path: Callback<String>,
    /// App-owned format selector and bounded transfer progress.
    pub formats: Signal<Option<book_loader::calibre::Choices>>,
    pub progress: Signal<Option<(u64, Option<u64>)>>,
    /// Keep the existing reader mounted behind Calibre preparation and its modal.
    pub retaining: Signal<bool>,
}

fn same_logical(left: &str, right: &str) -> bool {
    left == right
        || crate::library::backend::calibre::identity::Locator::parse(left)
            .ok()
            .zip(crate::library::backend::calibre::identity::Locator::parse(right).ok())
            .is_some_and(|(left, right)| left.logical == right.logical)
}

fn clear(mut s: Signals) {
    document::eval("window.__kaviPdf?.cancelPrepare();");
    clear_reader(s);
    s.loading.set(None);
    s.error.set(None);
}

fn clear_reader(mut s: Signals) {
    s.fixed_page_count.set(None);
    s.fixed_page.set(1);
    crate::reflow_resources::bind(None);
    s.loaded.set(book_loader::placeholder());
    s.page.set(None);
    s.scroll.set(None);
    s.anchor.set(None);
    s.signature.set(None);
    crate::pdf_reader::source::clear_current();
    document::eval("window.kaviLeaveReader&&window.kaviLeaveReader();");
}

fn publish(mut s: Signals, prepared: PreparedBook, record: bool) {
    if let (Some(calibre), Some(source)) = (
        &prepared.book.calibre,
        crate::history::writer::source(&prepared.book),
    ) {
        if crate::library::backend::calibre::identity::durable(&calibre.card.path)
            && crate::history::writer::deletion::reopened(&calibre.card.path, source).is_err()
        {
            s.error.set(Some((
                crate::i18n::tr("lib.delete.cleanup_failed"),
                calibre.card.path.clone(),
            )));
            s.loading.set(None);
            return;
        }
    }
    #[cfg(all(debug_assertions, feature = "trace_logs"))]
    let started = std::time::Instant::now();
    let position = book_loader::restore_position(&prepared.book);
    crate::pdf_reader::source::clear_current();
    s.fixed_page_count.set(None);
    s.fixed_page.set(position.page.unwrap_or(1).max(1));
    let (book, cache) = book_loader::accept(prepared, record);
    s.page.set(position.page);
    s.scroll.set(position.scroll);
    s.anchor.set(position.text_anchor);
    s.signature.set(position.layout_sig);
    crate::reflow_resources::bind(match &book.content {
        Some(book_loader::BookContent::Reflow(reflow)) => Some(reflow),
        _ => None,
    });
    s.loaded.set(book);
    s.loading.set(None);
    s.error.set(None);
    let book = s.loaded.peek();
    #[cfg(all(debug_assertions, feature = "trace_logs"))]
    tracing::debug!(path = ?book.path, elapsed_us = started.elapsed().as_micros(), "Book content published");
    if let Some(cache) = cache {
        crate::library::backend::smb::cache::writer::enqueue(cache);
    }
    if record && book.is_reflow() {
        let card = crate::history::calibre::touch(&book);
        drop(book);
        if let Some(card) = card {
            s.recent
                .with_mut(|entries| crate::history::calibre::update_recent(entries, card));
        }
    }
}

/// Install one opening owner; obsolete jobs cannot publish after a newer selection.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
#[allow(
    clippy::too_many_lines,
    reason = "One ordered opening transition owns cancellation, preparation and publication"
)]
pub fn use_open(mut signals: Signals) -> Actions {
    let mut caption = use_signal(|| None::<(String, String, String)>);
    let mut formats = use_signal(|| None::<book_loader::calibre::Choices>);
    let mut progress = use_signal(|| None::<(u64, Option<u64>)>);
    let mut retaining = use_signal(|| false);
    let mut request_path = use_signal(|| None::<String>);
    let mut request_source = use_signal(|| {
        None::<(
            crate::settings::LibraryDef,
            crate::library::calibre_catalogue::Revision,
        )>
    });
    let changes = use_hook(|| watch::channel(0_u64).0);
    let (mut opening_task, cancel, cancel_path) = use_cancellation(
        signals,
        &changes,
        request_path,
        formats,
        progress,
        retaining,
        request_source,
    );
    let libraries = use_memo(move || signals.settings.read().libraries.clone());
    use_effect(move || {
        let configured = libraries();
        if let Some((source, captured)) = request_source() {
            let current = crate::library::calibre_catalogue::revision(source.id);
            if current.changing || current.epoch != captured.epoch || !configured.contains(&source)
            {
                cancel.call(());
            }
        }
    });
    let open = use_callback(move |path: String| {
        if crate::app::modal::checkpoint_pending() {
            return;
        }
        if signals
            .deleting
            .peek()
            .as_deref()
            .is_some_and(|removed| same_logical(removed, &path))
        {
            return;
        }
        request_path.set(Some(path.clone()));
        changes.send_modify(|id| *id = id.wrapping_add(1));
        stop_publisher(opening_task);
        document::eval("window.__kaviPdf?.cancelPrepare();");
        formats.set(None);
        progress.set(None);
        let calibre = crate::library::backend::calibre::is_locator(&path);
        retaining.set(calibre && signals.loaded.peek().content.is_some());
        let (transfer, mut transfer_progress) = watch::channel((0, None));
        let source_revision = crate::library::backend::calibre::identity::Locator::parse(&path)
            .ok()
            .and_then(|key| {
                let root = key.source.locator();
                signals
                    .settings
                    .peek()
                    .libraries
                    .iter()
                    .find(|lib| lib.uri == root)
                    .map(|lib| {
                        (
                            lib.clone(),
                            crate::library::calibre_catalogue::revision(lib.id),
                        )
                    })
            });
        request_source.set(source_revision.clone());
        let owner = Owner {
            receiver: changes.subscribe(),
            id: *changes.borrow(),
            // One immutable snapshot per opening keeps the blocking worker independent
            // of UI signals and includes libraries added during a read-only session.
            libraries: std::sync::Arc::from(signals.settings.peek().libraries.clone()),
            progress: transfer,
        };
        let logical = crate::library::backend::calibre::identity::Locator::parse(&path)
            .map_or_else(|_| path.clone(), |key| key.logical);
        let info = caption
            .peek()
            .as_ref()
            .filter(|(key, _, _)| key == &logical)
            .map_or_else(
                || {
                    signals
                        .books
                        .peek()
                        .iter()
                        .chain(signals.recent.peek().iter())
                        .find(|book| book.path == logical)
                        .map_or_else(
                            || {
                                (
                                    if calibre {
                                        crate::i18n::tr("calibre.book")
                                    } else {
                                        path.rsplit('/').next().unwrap_or(&path).to_owned()
                                    },
                                    String::new(),
                                )
                            },
                            |book| (book.title.clone(), book.authors.clone()),
                        )
                },
                |(_, title, author)| (title.clone(), author.clone()),
            );
        if calibre {
            signals.error.set(None);
        } else {
            clear(signals);
        }
        signals.loading.set(Some(info));
        signals.library_open.set(false);
        #[cfg(all(debug_assertions, feature = "trace_logs"))]
        tracing::debug!(
            request = owner.id,
            remote = book_loader::is_remote(&path),
            "Book opening started"
        );
        #[cfg(feature = "perf_metrics")]
        crate::perf_metrics::record(crate::perf_metrics::Event::Opening { request: owner.id });
        let changes = changes.clone();
        let task = spawn(async move {
            let remote = book_loader::is_remote(&path);
            let expires = tokio::time::Instant::now()
                + if calibre {
                    crate::library::backend::calibre::download::DEADLINE
                } else {
                    worker::DEADLINE
                };
            let operation = worker::prepare(owner.clone(), path.clone(), remote);
            let result = if remote {
                let operation = tokio::time::timeout_at(expires, operation);
                tokio::pin!(operation);
                loop {
                    tokio::select! {
                        result = &mut operation => break result,
                        update = transfer_progress.changed(), if calibre => {
                            if update.is_err() { break operation.await; }
                            if owner.current() { progress.set(Some(*transfer_progress.borrow_and_update())); }
                        }
                    }
                }
                    .unwrap_or(Err(Failure::Timeout))
            } else {
                operation.await
            };
            if !owner.current() {
                return;
            }
            progress.set(None);
            if calibre && !source_current(&signals, source_revision.as_ref()) {
                signals.loading.set(None);
                signals.error.set(Some((
                    crate::library::backend::calibre::error::Error::SourceChanged.message(),
                    path,
                )));
                return;
            }
            match result {
                Ok((prepared, cached)) => {
                    if let Some(error) = prepared.book.error.clone() {
                        signals.error.set(Some((error, path.clone())));
                        signals.loading.set(None);
                        return;
                    }
                    if calibre {
                        let validation =
                            tokio::time::timeout_at(expires, pdf::validate(&prepared, owner.id))
                                .await;
                        if !owner.current() {
                            return;
                        }
                        let result =
                            validation.unwrap_or_else(|_| Err(errors::message(&Failure::Timeout)));
                        if let Err(error) = result {
                            signals.error.set(Some((error, path)));
                            signals.loading.set(None);
                            return;
                        }
                        if !source_current(&signals, source_revision.as_ref()) {
                            document::eval("window.__kaviPdf?.cancelPrepare();");
                            signals.error.set(Some((
                                crate::library::backend::calibre::error::Error::SourceChanged
                                    .message(),
                                path,
                            )));
                            signals.loading.set(None);
                            return;
                        }
                    }
                    publish(signals, prepared, true);
                    retaining.set(false);
                    #[cfg(all(debug_assertions, feature = "trace_logs"))]
                    tracing::debug!(request = owner.id, cached, "Book opening accepted");
                    if cached {
                        let refresh = tokio::time::timeout(
                            worker::DEADLINE,
                            worker::remote(owner.clone(), path.clone(), true),
                        )
                        .await;
                        if !owner.current() {
                            return;
                        }
                        if let Ok(Ok(Some(prepared))) = refresh {
                            if signals.loaded.peek().path.as_deref() == Some(path.as_str()) {
                                publish(signals, prepared, false);
                            }
                        } else if refresh.is_err() {
                            changes.send_modify(|id| *id = id.wrapping_add(1));
                        }
                    }
                }
                Err(Failure::Formats(choices)) => {
                    signals.loading.set(None);
                    formats.set(Some(choices));
                }
                Err(Failure::Cancelled) => {
                    signals.loading.set(None);
                }
                Err(error) => {
                    let text = errors::message(&error);
                    #[cfg(all(debug_assertions, feature = "trace_logs"))]
                    tracing::warn!(request = owner.id, error = ?error, "Book opening terminated");
                    changes.send_modify(|id| *id = id.wrapping_add(1));
                    signals.error.set(Some((text, path)));
                    signals.loading.set(None);
                }
            }
        });
        opening_task.set(Some(task));
    });
    let open_named = use_callback(move |(path, title, author): (String, String, String)| {
        let logical = crate::library::backend::calibre::identity::Locator::parse(&path)
            .map_or_else(|_| path.clone(), |key| key.logical);
        caption.set(Some((logical, title, author)));
        open.call(path);
    });
    let actions = Actions {
        open,
        open_named,
        cancel,
        cancel_path,
        formats,
        progress,
        retaining,
    };
    use_context_provider(move || actions);
    actions
}

fn use_cancellation(
    mut signals: Signals,
    changes: &watch::Sender<u64>,
    mut request_path: Signal<Option<String>>,
    mut formats: Signal<Option<book_loader::calibre::Choices>>,
    mut progress: Signal<Option<(u64, Option<u64>)>>,
    mut retaining: Signal<bool>,
    mut request_source: Signal<
        Option<(
            crate::settings::LibraryDef,
            crate::library::calibre_catalogue::Revision,
        )>,
    >,
) -> (Signal<Option<Task>>, Callback<()>, Callback<String>) {
    let opening_task = use_signal(|| None::<Task>);
    let cleanup = changes.clone();
    use_drop(move || cleanup.send_modify(|id| *id = id.wrapping_add(1)));
    let cancellation = changes.clone();
    let cancel = use_callback(move |()| {
        let retained = request_path
            .peek()
            .as_deref()
            .is_some_and(crate::library::backend::calibre::is_locator);
        request_path.set(None);
        request_source.set(None);
        cancellation.send_modify(|id| *id = id.wrapping_add(1));
        stop_publisher(opening_task);
        formats.set(None);
        progress.set(None);
        retaining.set(false);
        if retained {
            signals.loading.set(None);
            signals.error.set(None);
        } else {
            clear(signals);
        }
    });
    let path_cancellation = changes.clone();
    let cancel_path = use_callback(move |path: String| {
        let requested = request_path
            .peek()
            .as_deref()
            .is_some_and(|active| same_logical(&path, active));
        let loaded = signals
            .loaded
            .peek()
            .path
            .as_deref()
            .is_some_and(|active| same_logical(&path, active));
        if requested {
            document::eval("window.__kaviPdf?.cancelPrepare();");
            path_cancellation.send_modify(|id| *id = id.wrapping_add(1));
            stop_publisher(opening_task);
            request_path.set(None);
            request_source.set(None);
            formats.set(None);
            progress.set(None);
            signals.loading.set(None);
            signals.error.set(None);
        }
        if loaded {
            signals.skip_recent_refresh.set(true);
            clear_reader(signals);
        }
        if requested || loaded {
            retaining.set(false);
        }
    });
    (opening_task, cancel, cancel_path)
}

fn source_current(
    signals: &Signals,
    owner: Option<&(
        crate::settings::LibraryDef,
        crate::library::calibre_catalogue::Revision,
    )>,
) -> bool {
    owner.is_some_and(|(library, revision)| {
        !revision.changing
            && !crate::library::calibre_catalogue::revision(library.id).changing
            && crate::library::calibre_catalogue::revision(library.id).epoch == revision.epoch
            && signals.settings.peek().libraries.contains(library)
    })
}

fn stop_publisher(mut task: Signal<Option<Task>>) {
    let current = task.with_mut(Option::take);
    if let Some(current) = current {
        // Dioxus drops this UI-thread future synchronously. No publication can
        // resume after this barrier; worker checkpoints cancel read-only preparation.
        current.cancel();
    }
}
