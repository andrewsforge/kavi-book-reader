//! App-owned PDF preference and editing destination for the current source.

use crate::{
    book_loader::LoadedBook,
    history::{pdf_view::Mode, writer::Source},
};
use dioxus::prelude::*;

#[derive(Clone)]
struct Loaded {
    path: String,
    source: Source,
    mode: Mode,
    document_seq: u64,
    failed: bool,
    opening_failed: bool,
}

/// Copyable handles; values are owned by the App, never the settings modal.
#[derive(Clone, Copy)]
pub struct State {
    book: Signal<LoadedBook>,
    value: Signal<Option<Loaded>>,
}

/// Install the current-source view owner before reader and settings hooks.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn install(book: Signal<LoadedBook>) -> State {
    let state = State {
        book,
        value: use_signal(|| None),
    };
    use_context_provider(move || state);
    state
}

impl State {
    fn matches(self, path: &str, source: Source) -> bool {
        let book = self.book.peek();
        book.is_fixed()
            && book.path.as_deref() == Some(path)
            && crate::history::writer::source(&book) == Some(source)
    }

    /// Accept one asynchronous preference load only for its captured source.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(crate) fn accept(mut self, path: String, source: Source, result: &Result<Mode, String>) {
        if self.matches(&path, source) {
            self.value.set(Some(Loaded {
                path,
                source,
                mode: result.as_ref().copied().unwrap_or_default(),
                document_seq: 0,
                failed: result.is_err(),
                opening_failed: false,
            }));
        }
    }

    /// Attach editing to the opened bridge sequence, never a previously closed PDF.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(crate) fn attach(mut self, path: &str, source: Source, document_seq: u64) {
        if self.matches(path, source) {
            self.value.with_mut(|value| {
                if let Some(value) = value
                    .as_mut()
                    .filter(|v| v.path == path && v.source == source)
                {
                    value.document_seq = document_seq;
                }
            });
        }
    }

    /// Current mode when metadata and bridge identity are both ready.
    #[must_use]
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(crate) fn mode(self) -> Option<Mode> {
        self.value
            .read()
            .as_ref()
            .filter(|v| !v.opening_failed && v.document_seq != 0 && self.matches(&v.path, v.source))
            .map(|v| v.mode)
    }

    /// Whether the current source's metadata failed to load.
    #[must_use]
    pub(crate) fn failed(self) -> bool {
        self.value
            .read()
            .as_ref()
            .is_some_and(|v| v.failed && self.matches(&v.path, v.source))
    }

    /// Terminal opening errors are not an indefinitely pending metadata lookup.
    #[must_use]
    pub(crate) fn unavailable(self) -> bool {
        self.value
            .read()
            .as_ref()
            .is_some_and(|v| v.opening_failed && self.matches(&v.path, v.source))
    }

    /// Mark the captured opening as terminal; reopening supplies a fresh owner.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(crate) fn open_failed(mut self, path: &str, source: Source) {
        if !self.matches(path, source) {
            return;
        }
        self.value.with_mut(|value| {
            if let Some(value) = value
                .as_mut()
                .filter(|v| v.path == path && v.source == source)
            {
                value.opening_failed = true;
            }
        });
    }

    /// Retry a failed addressed lookup without reopening the PDF.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(crate) fn retry(self) {
        if !self.failed() {
            return;
        }
        // The task owns one captured destination; newer sources cannot receive its reply.
        let Some(value) = self.value.peek().clone() else {
            return;
        };
        spawn(async move {
            let key = value.path.clone();
            let result = tokio::task::spawn_blocking(move || crate::history::pdf_view::load(&key))
                .await
                .map_err(|e| e.to_string())
                .and_then(|result| result);
            let mode = result.as_ref().copied().unwrap_or_default();
            if !self.failed() {
                return;
            }
            self.accept(value.path.clone(), value.source, &result);
            self.attach(&value.path, value.source, value.document_seq);
            if self.matches(&value.path, value.source) && self.mode().is_some() {
                document::eval(&format!(
                    "window.__kaviPdfBridge&&window.__kaviPdfBridge.setViewMode('{}',{});",
                    mode.token(),
                    value.document_seq
                ));
            }
        });
    }

    /// Persist and apply one explicit edit to the same current PDF.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(crate) fn edit(mut self, mode: Mode) {
        if self.mode().is_none() {
            return;
        }
        // One captured metadata row is owned by the writer and bridge operation.
        let Some(mut value) = self.value.peek().clone() else {
            return;
        };
        if !self.matches(&value.path, value.source) || (!value.failed && value.mode == mode) {
            return;
        }
        value.mode = mode;
        value.failed = false;
        crate::history::writer::save_pdf_view(&value.path, value.source, mode);
        document::eval(&format!(
            "window.__kaviPdfBridge&&window.__kaviPdfBridge.setViewMode('{}',{});",
            mode.token(),
            value.document_seq
        ));
        self.value.set(Some(value));
    }
}
