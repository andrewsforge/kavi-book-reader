//! Acknowledged reading and settings state before any possible process replacement.

#![allow(
    clippy::future_not_send,
    reason = "Checkpoint futures retain Dioxus local signals and WebView eval on their owning UI executor"
)]

#[cfg(feature = "perf_metrics")]
mod diagnostics;
#[cfg(feature = "perf_metrics")]
pub use diagnostics::request as request_diagnostics;

use crate::{
    app::modal::checkpoint::{self, Hold, Witness as HoldWitness},
    book_loader::{BookContent, LoadedBook},
    history::writer::{barrier, Source},
    settings::{self, SaveReceipt, Settings},
};
use dioxus::prelude::*;
use std::{
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};
use tokio::sync::{oneshot, watch};

static NEXT_READER: AtomicU64 = AtomicU64::new(1);
const DEADLINE: Duration = Duration::from_secs(8);

/// The latest device-settings writer acknowledgement; absent before the first write.
pub type SavedSettings = watch::Receiver<Option<Option<SaveReceipt>>>;

#[derive(Clone, Copy)]
struct Slot(Signal<Option<Reader>>);

#[derive(Clone)]
struct Reader {
    key: u64,
    cfg: Signal<Settings>,
    loaded: Signal<LoadedBook>,
    loading: Signal<Option<(String, String)>>,
    closing: Signal<bool>,
    started: Signal<bool>,
    saved: SavedSettings,
}

/// The root callback for an explicit, serialized pre-commit checkpoint request.
pub type Request = Callback<oneshot::Sender<Result<Proof, Error>>>;

/// A bounded reason not to authorize process replacement.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[cfg_attr(feature = "perf_metrics", derive(serde::Serialize))]
#[cfg_attr(feature = "perf_metrics", serde(rename_all = "snake_case"))]
pub enum Error {
    /// A hold could not be acquired in a valid foreground presentation.
    Busy,
    /// The current book or a visible page is not ready to capture.
    ReaderNotReady,
    /// The reader/source, viewport position or settings changed during the hold.
    Changed,
    /// A preceding history write did not commit or its position could not be read back.
    History,
    /// The actual Settings value did not receive a successful commit.
    Settings,
    /// The bounded checkpoint did not finish in time.
    Timeout,
    /// The root owner or its browser channel is unavailable.
    Bridge,
}

#[derive(PartialEq, Eq)]
struct Book {
    path: Option<String>,
    source: Option<Source>,
    kind: &'static str,
}

#[derive(PartialEq, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Visible {
    Welcome,
    Page {
        page: u32,
        anchor: Option<String>,
        signature: String,
    },
    Scroll {
        offset: f64,
    },
    Fixed {
        page: u32,
        generation: u64,
    },
}

/// A durable proof and the reader-input hold that must survive through native admission.
pub struct Proof {
    hold: Hold,
    slot: Slot,
    key: u64,
    book: Book,
    visible: Visible,
    settings: SaveReceipt,
    history: barrier::Receipt,
}

/// The thread-safe input and disk acknowledgements needed at the JNI boundary.
pub(super) struct Witness {
    hold: HoldWitness,
    history: barrier::Receipt,
    saved: SavedSettings,
    settings: SaveReceipt,
}

impl Witness {
    /// Reject a superseded input hold, history generation or Settings acknowledgement.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(super) fn current(&self) -> bool {
        self.hold.current()
            && self.history.current()
            && self.saved.has_changed().is_ok()
            && *self.saved.borrow() == Some(Some(self.settings))
    }
}

/// Inspect the real checkpoint result without recording a book path or position.
#[cfg(feature = "perf_metrics")]
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) fn record(result: &Result<Proof, Error>, duration: Duration) {
    let mode = result.as_ref().ok().map(|proof| match proof.visible {
        Visible::Welcome => "welcome",
        Visible::Page { .. } => "paged",
        Visible::Scroll { .. } => "scroll",
        Visible::Fixed { .. } => "fixed",
    });
    super::observations::storage::checkpoint(mode, result.as_ref().err().copied(), duration);
}

/// Use the actual Settings save effect and retain its one acknowledged digest, not a second store.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn use_settings(cfg: Signal<Settings>) -> SavedSettings {
    let (writer, saved) = use_hook(|| watch::channel(None));
    use_effect(move || {
        let acknowledgement = settings::save(&cfg());
        writer.send_modify(|latest| *latest = Some(acknowledgement));
    });
    saved
}

/// Point the root checkpoint owner at the live reader and discard stale App registrations.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn use_reader(
    cfg: Signal<Settings>,
    loaded: Signal<LoadedBook>,
    loading: Signal<Option<(String, String)>>,
    closing: Signal<bool>,
    started: Signal<bool>,
    saved: SavedSettings,
) {
    let mut slot = use_context::<Slot>().0;
    let key = use_hook(|| {
        NEXT_READER
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |value| {
                value.checked_add(1)
            })
            .ok()
    });
    use_effect(move || {
        if let Some(key) = key {
            slot.set(Some(Reader {
                key,
                cfg,
                loaded,
                loading,
                closing,
                started,
                saved: saved.clone(),
            }));
        }
    });
    use_drop(move || {
        if slot
            .peek()
            .as_ref()
            .is_some_and(|reader| Some(reader.key) == key)
        {
            slot.set(None);
        }
    });
}

/// Install the single root-owned preparation callback; it never creates an installer session.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) fn install() {
    let slot = Slot(use_signal(|| None));
    use_context_provider(|| slot);
    let request: Request = use_callback(move |reply: oneshot::Sender<Result<Proof, Error>>| {
        spawn(async move {
            let result = tokio::time::timeout(DEADLINE, prepare(slot))
                .await
                .map_err(|_| Error::Timeout)
                .and_then(|value| value);
            if reply.send(result).is_err() {
                #[cfg(all(debug_assertions, feature = "trace_logs"))]
                tracing::debug!("Checkpoint caller disappeared; the input hold is released");
            }
        });
    });
    use_context_provider(|| request);
    #[cfg(feature = "perf_metrics")]
    diagnostics::install(request);
}

fn prepare(slot: Slot) -> impl std::future::Future<Output = Result<Proof, Error>> {
    // Capture the local Dioxus ownership before returning the UI-thread future.
    let start = (|| {
        let hold = checkpoint::acquire().ok_or(Error::Busy)?;
        let reader = slot
            .0
            .peek()
            .as_ref()
            .cloned()
            .ok_or(Error::ReaderNotReady)?;
        let book = reader.book()?;
        let expected = settings::fingerprint(&reader.cfg.peek()).ok_or(Error::Settings)?;
        Ok((hold, reader, book, expected))
    })();
    async move {
        let (hold, reader, book, expected) = start?;
        let visible = capture(hold.epoch(), &book).await?;
        if !hold.current()
            || slot
                .0
                .peek()
                .as_ref()
                .is_none_or(|current| current.key != reader.key)
            || reader.book()? != book
        {
            return Err(Error::Changed);
        }
        let position = visible.position(&book)?;
        let (history, ()) = tokio::try_join!(
            async {
                barrier::acknowledge(position)
                    .await
                    .map_err(|_| Error::History)
            },
            await_settings(reader.saved, expected),
        )?;
        let proof = Proof {
            hold,
            slot,
            key: reader.key,
            book,
            visible,
            settings: expected,
            history,
        };
        proof.confirm().await?;
        Ok(proof)
    }
}

async fn await_settings(mut saved: SavedSettings, expected: SaveReceipt) -> Result<(), Error> {
    loop {
        let outcome = *saved.borrow_and_update();
        match outcome {
            Some(Some(receipt)) if receipt == expected => return Ok(()),
            Some(None) => return Err(Error::Settings),
            _ => saved.changed().await.map_err(|_| Error::Settings)?,
        }
    }
}

impl Proof {
    /// Revalidate the actual position and exact durable owner immediately before native admission.
    /// Keep this value alive through the admitted native action so input stays held.
    ///
    /// # Errors
    /// Rejects superseded reader contents, settings, position, or focus/gate ownership.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn confirm(&self) -> impl std::future::Future<Output = Result<(), Error>> + '_ {
        let current = self.current();
        async move {
            current?;
            if capture(self.hold.epoch(), &self.book).await? != self.visible {
                return Err(Error::Changed);
            }
            self.current()
        }
    }

    /// Bind the native worker to the same acknowledgement while this proof owns the input hold.
    ///
    /// # Errors
    /// Rejects a proof that no longer belongs to the current reader or durable state.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(super) fn witness(&self) -> Result<Witness, Error> {
        self.current()?;
        let saved = self
            .slot
            .0
            .peek()
            .as_ref()
            .ok_or(Error::Changed)?
            .saved
            .clone();
        Ok(Witness {
            hold: self.hold.witness(),
            history: self.history,
            saved,
            settings: self.settings,
        })
    }

    fn current(&self) -> Result<(), Error> {
        if !self.hold.current() || !self.history.current() {
            return Err(Error::Changed);
        }
        let reader = self
            .slot
            .0
            .peek()
            .as_ref()
            .filter(|reader| reader.key == self.key)
            .cloned()
            .ok_or(Error::Changed)?;
        if reader.book()? != self.book
            || settings::fingerprint(&reader.cfg.peek()) != Some(self.settings)
            || *reader.saved.borrow() != Some(Some(self.settings))
        {
            return Err(Error::Changed);
        }
        Ok(())
    }
}

impl Reader {
    fn book(&self) -> Result<Book, Error> {
        if !*self.started.peek() || *self.closing.peek() || self.loading.peek().is_some() {
            return Err(Error::ReaderNotReady);
        }
        let loaded = self.loaded.peek();
        let kind = match loaded.content.as_ref() {
            Some(BookContent::Reflow(_)) => "reflow",
            Some(BookContent::Fixed(_)) => "fixed",
            None if loaded.path.is_none() => "welcome",
            None => return Err(Error::ReaderNotReady),
        };
        Ok(Book {
            path: loaded.path.clone(),
            source: crate::history::writer::source(&loaded),
            kind,
        })
    }
}

impl Visible {
    fn position(&self, book: &Book) -> Result<Option<barrier::Position>, Error> {
        let locator = match self {
            Self::Welcome if book.kind == "welcome" => return Ok(None),
            Self::Page {
                page,
                anchor,
                signature,
            } if book.kind == "reflow" => barrier::Locator::Page {
                page: *page,
                anchor: anchor.clone(),
                signature: Some(signature.clone()),
            },
            Self::Fixed { page, .. } if book.kind == "fixed" => barrier::Locator::Page {
                page: *page,
                anchor: None,
                signature: None,
            },
            Self::Scroll { offset } if book.kind == "reflow" => barrier::Locator::Scroll(*offset),
            _ => return Err(Error::ReaderNotReady),
        };
        Ok(Some(barrier::Position {
            path: book.path.clone().ok_or(Error::ReaderNotReady)?,
            source: book.source.ok_or(Error::ReaderNotReady)?,
            locator,
        }))
    }
}

fn capture(epoch: u64, book: &Book) -> impl std::future::Future<Output = Result<Visible, Error>> {
    let request = serde_json::json!({"epoch": epoch, "kind": book.kind,
        "source": book.source.filter(|(kind, _)| *kind == "reflow").map(|(_, id)| id.to_string())});
    let read = document::eval(&format!(
        "const request={request};\n{}",
        include_str!("checkpoint/capture.js")
    ));
    async move {
        tokio::time::timeout(Duration::from_secs(2), read.join::<Option<Visible>>())
            .await
            .map_err(|_| Error::Timeout)?
            .map_err(|_| Error::Bridge)?
            .ok_or(Error::ReaderNotReady)
    }
}
