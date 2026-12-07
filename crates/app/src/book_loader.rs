//! Loading a book into [`LoadedBook`] and choosing the book at startup.
//!
//! Startup order: CLI argument (desktop) → the last-read book from
//! history. There is no built-in placeholder book: when there is nothing to open (first
//! launch), a welcome screen is shown (see `welcome` in `main`), and
//! `loaded` holds an empty [`placeholder`]. `path` is the persistence key for the reading
//! position; for the empty placeholder and errors it is `None` (we don't remember the position).

use std::sync::Arc;

use ebook_engine::{book::Book, container::CancelCheck, dom::TocEntry};

pub mod calibre;
mod reflow;
pub use reflow::ReflowBook;

use crate::history;
use crate::i18n::tr;

const PDF_SCAN_BYTES: usize = 1024;

/// A loaded content payload, split by layout model.
#[derive(Clone)]
pub enum BookContent {
    /// Reflowable ebook content rendered through the existing HTML paginator.
    Reflow(Arc<ReflowBook>),
    /// Fixed-layout PDF content.
    Fixed(PdfBook),
}

/// Fixed-layout PDF payload scaffold.
#[derive(Clone)]
pub struct PdfBook {
    /// Original PDF bytes served to the webview renderer; the shared buffer is
    /// also the document identity for the open/first-render consumer.
    pub bytes: Arc<[u8]>,
    /// Page count, unknown until the PDF renderer parses the document.
    pub page_count: Option<u32>,
}

/// A loaded book, ready to display.
#[derive(Clone)]
pub struct LoadedBook {
    /// Position-persistence key (`None` — the position is not remembered: demo/error).
    pub path: Option<String>,
    /// Calibre logical metadata and content validator, absent for local/SMB books.
    pub calibre: Option<crate::history::calibre::Entry>,
    pub title: String,
    /// The book's author(s) — for the header caption (empty if not in the metadata).
    pub author: String,
    /// Loaded content payload (`None` — placeholder or load error).
    pub content: Option<BookContent>,
    /// File mtime — part of the pagination cache key.
    pub mtime: u64,
    /// Observed input byte length — part of the pagination cache key.
    pub size: u64,
    /// Open-error text (`None` — success). If set, we do NOT show the book and
    /// instead display an error overlay with an "OK" button (returns to the previous book).
    pub error: Option<String>,
}

impl LoadedBook {
    /// Appearance follows the logical book; representation positions use `path`.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    #[must_use]
    pub fn appearance_key(&self) -> Option<String> {
        let path = self.path.as_deref()?;
        if !crate::library::backend::calibre::identity::durable(path) {
            return None;
        }
        Some(
            self.calibre
                .as_ref()
                .map_or(path, |entry| entry.card.path.as_str())
                .to_owned(),
        )
    }

    /// Pagination additionally binds the exact downloaded bytes; session books have no disk cache.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    #[must_use]
    pub fn pagination_key(&self) -> Option<String> {
        let path = self.path.as_deref()?;
        if !crate::library::backend::calibre::identity::durable(path) {
            return None;
        }
        match self.content.as_ref()? {
            BookContent::Reflow(book) => Some(format!("{path}/content/{}", book.layout_digest)),
            BookContent::Fixed(_) => None,
        }
    }
    /// Returns `true` when the loaded content is reflowable.
    #[must_use]
    pub const fn is_reflow(&self) -> bool {
        matches!(self.content, Some(BookContent::Reflow(_)))
    }

    /// Returns `true` when the loaded content is fixed-layout.
    #[must_use]
    pub const fn is_fixed(&self) -> bool {
        matches!(self.content, Some(BookContent::Fixed(_)))
    }

    /// Identity of the loaded fixed document: the shared byte buffer. A same-path
    /// reopen loads a new buffer, so pointer equality distinguishes reopenings that
    /// path comparison cannot.
    #[must_use]
    pub fn fixed_bytes(&self) -> Option<Arc<[u8]>> {
        match &self.content {
            Some(BookContent::Fixed(book)) => Some(Arc::clone(&book.bytes)),
            _ => None,
        }
    }

    /// Reflow CSS for the current book, or an empty stylesheet for fixed/error content.
    #[must_use]
    pub fn book_css(&self) -> &str {
        match &self.content {
            Some(BookContent::Reflow(book)) => &book.book_css,
            _ => "",
        }
    }

    /// Already materialized scroll HTML; paged-only, fixed and error content return an empty body.
    #[cfg(all(debug_assertions, feature = "trace_logs"))]
    #[must_use]
    pub fn body_html(&self) -> &str {
        match &self.content {
            Some(BookContent::Reflow(book)) => {
                book.cached_scroll_html().map_or("", |value| value.as_ref())
            }
            _ => "",
        }
    }

    /// Table of contents for reflowable content.
    #[must_use]
    pub fn toc(&self) -> &[TocEntry] {
        match &self.content {
            Some(BookContent::Reflow(book)) => &book.toc,
            _ => &[],
        }
    }

    /// Document model for Rust pagination.
    #[must_use]
    pub fn reflow_doc(&self) -> Option<Arc<ebook_engine::dom::Document>> {
        match &self.content {
            Some(BookContent::Reflow(book)) => Some(book.doc.clone()),
            _ => None,
        }
    }

    /// Known page count for fixed-layout content.
    #[must_use]
    pub const fn fixed_page_count(&self) -> Option<u32> {
        match &self.content {
            Some(BookContent::Fixed(book)) => book.page_count,
            _ => None,
        }
    }
}

/// A remote path is ANY URI with a scheme (`smb://`, and others later), not a local
/// file: dispatched to its source owner rather than read from disk.
/// The marker is the presence of `://`, without binding to a specific scheme.
#[must_use]
pub fn is_remote(path: &str) -> bool {
    path.contains("://")
}

/// Path of the startup book: CLI argument (desktop) or the last one from history, if
/// it can be restored (remote — from cache, local — file present). `None`
/// means there is no startup book (first launch): `main` will show the welcome screen.
#[must_use]
pub fn start_target() -> Option<String> {
    // std::env::args() MUST NOT be called on Android: the app is a cdylib under the JVM,
    // a Rust runtime without argc/argv, and args() panics with a capacity overflow on garbage.
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    if let Some(path) = std::env::args().nth(1) {
        return Some(path);
    }
    let last = history::last_book()?;
    // SMB can restore its cache; Calibre cold restoration requires its configured server.
    (is_remote(&last) || std::path::Path::new(&last).exists()).then_some(last)
}

/// Empty placeholder "book": `loaded` holds it when there is nothing to open (first
/// launch; returning after an error with no previous book). `main` uses it to render
/// the welcome screen instead of the reader; it also provides an instant first render
/// while the last book loads asynchronously (instead of a blank webview screen).
#[must_use]
pub const fn placeholder() -> LoadedBook {
    LoadedBook {
        path: None,
        calibre: None,
        title: String::new(),
        author: String::new(),
        content: None,
        mtime: 0,
        size: 0,
        error: None,
    }
}

/// Load a book by file path (CLI, library, history).
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip(cancelled))
)]
#[must_use]
pub fn load_book_path(path: &str, cancelled: CancelCheck) -> LoadedBook {
    // This synchronous route only handles SMB cache reads. Calibre acquisition is
    // separately dispatched by the opening worker and never uses this byte slot.
    if is_remote(path) {
        return load_smb_from_cache(path, cancelled)
            .unwrap_or_else(|| error_book(tr("error.remote_uncached")));
    }
    // Canonical absolute path: history and library-cache keys are written
    // by a scan from the library root — a relative CLI path ("Books/x.fb2")
    // did not find a record, and last_open/history missed the DB (P-009).
    let canon = std::fs::canonicalize(path)
        .map_or_else(|_| path.to_owned(), |p| p.to_string_lossy().into_owned());
    let path = canon.as_str();
    let mtime = std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs());
    #[cfg(any(
        feature = "perf_metrics",
        all(debug_assertions, feature = "trace_logs")
    ))]
    let started = std::time::Instant::now();
    let book = match std::fs::read(path) {
        Ok(bytes) => {
            #[cfg(feature = "perf_metrics")]
            crate::perf_metrics::record(crate::perf_metrics::Event::InputRead {
                bytes: bytes.len(),
                duration_us: started.elapsed().as_micros(),
            });
            #[cfg(all(debug_assertions, feature = "trace_logs"))]
            tracing::debug!(
                bytes = bytes.len(),
                elapsed_us = started.elapsed().as_micros(),
                "Book input read"
            );
            loaded_from_bytes(bytes, Some(path.to_owned()), mtime, cancelled)
        }
        Err(e) => return error_book(format!("{} {e}", tr("error.read_failed"))),
    };
    book
}

fn loaded_from_bytes(
    bytes: Vec<u8>,
    path: Option<String>,
    mtime: u64,
    cancelled: CancelCheck,
) -> LoadedBook {
    loaded_from_shared(Arc::from(bytes), path, mtime, cancelled, None)
}

fn loaded_from_shared(
    bytes: Arc<[u8]>,
    path: Option<String>,
    mtime: u64,
    cancelled: CancelCheck,
    digest: Option<&str>,
) -> LoadedBook {
    use sha2::{Digest as _, Sha256};
    if has_pdf_signature(&bytes) {
        return loaded_from_pdf(bytes, path, mtime);
    }
    if path.as_deref().is_some_and(has_pdf_extension) {
        return error_book(tr("error.open_failed"));
    }
    let size = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
    let computed;
    let content_digest = if let Some(digest) = digest {
        digest
    } else {
        computed = format!("{:x}", Sha256::digest(&bytes));
        &computed
    };
    #[cfg(any(
        feature = "perf_metrics",
        all(debug_assertions, feature = "trace_logs")
    ))]
    let started = std::time::Instant::now();
    match Book::open_detect_shared(bytes, Some(cancelled)) {
        Ok(book) => {
            #[cfg(feature = "perf_metrics")]
            crate::perf_metrics::record(crate::perf_metrics::Event::InputParsed {
                bytes: size,
                duration_us: started.elapsed().as_micros(),
            });
            #[cfg(all(debug_assertions, feature = "trace_logs"))]
            tracing::debug!(
                bytes = size,
                elapsed_us = started.elapsed().as_micros(),
                "Book parsed"
            );
            reflow::prepare(book, path, mtime, size, content_digest)
        }
        Err(e) => error_book(format!("{} {e}", tr("error.open_failed"))),
    }
}

fn has_pdf_signature(bytes: &[u8]) -> bool {
    bytes
        .get(..bytes.len().min(PDF_SCAN_BYTES))
        .is_some_and(|head| head.windows(b"%PDF-".len()).any(|w| w == b"%PDF-"))
}

fn has_pdf_extension(path: &str) -> bool {
    std::path::Path::new(path)
        .extension()
        .and_then(std::ffi::OsStr::to_str)
        .is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"))
}

fn title_from_path(path: Option<&str>) -> String {
    path.and_then(|p| p.rsplit('/').next())
        .and_then(|name| {
            name.rsplit_once('.')
                .map_or(Some(name), |(stem, _)| Some(stem))
        })
        .filter(|name| !name.is_empty())
        .map_or_else(|| tr("common.untitled"), str::to_owned)
}

fn loaded_from_pdf(bytes: Arc<[u8]>, path: Option<String>, mtime: u64) -> LoadedBook {
    let title = title_from_path(path.as_deref());
    let size = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
    LoadedBook {
        path,
        calibre: None,
        title,
        author: String::new(),
        content: Some(BookContent::Fixed(PdfBook {
            bytes,
            page_count: None,
        })),
        mtime,
        size,
        error: None,
    }
}

/// Error book: `msg` — short text for the error overlay (the "OK" button returns to
/// the previous book). The same text is duplicated into the body — in case it's shown as is.
#[must_use]
pub fn error_book(msg: String) -> LoadedBook {
    LoadedBook {
        path: None,
        calibre: None,
        title: tr("error.title"),
        author: String::new(),
        content: None,
        mtime: 0,
        size: 0,
        error: Some(msg),
    }
}

/// Saved book position — for a one-time restore on opening.
#[must_use]
pub fn restore_position(book: &LoadedBook) -> history::BookPos {
    book.path
        .as_deref()
        .and_then(history::position)
        .map(|mut pos| {
            if book.calibre.as_ref().is_some_and(|entry| {
                entry
                    .reading_digest
                    .as_ref()
                    .zip(pos.reading_digest.as_ref())
                    .is_some_and(|(new, old)| new != old)
            }) {
                // Reflow anchors can relocate changed text; old numeric coordinates cannot.
                pos.page = None;
                pos.scroll = None;
                pos.layout_sig = None;
            }
            // Exact-byte changes invalidate layout through pagination_key/signature.
            // A PDF's same-format page is clamped by its current renderer/page count.
            pos
        })
        .unwrap_or_default()
}

// ─── SMB books (P-011): always online, cache holds exactly one latest ───

use crate::library::backend::smb;
use crate::library::creds::{CredentialStore as _, SmbCreds};

/// Credentials of the library that owns the smb book (from the opening snapshot);
/// library deleted/not found → anonymous.
fn creds_for(path: &str, libraries: &[crate::settings::LibraryDef]) -> SmbCreds {
    for lib in libraries {
        if let Some(root) = crate::library::backend::uri_root(&lib.uri) {
            if crate::library::backend::path_under(&root, path) {
                return crate::library::creds::store()
                    .get(&lib.uri)
                    .unwrap_or_default();
            }
        }
    }
    SmbCreds::anonymous()
}

/// Open an smb book from the local cache (instant, offline-friendly).
/// `None` — the cache holds a different book or there is no cache.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip(cancelled))
)]
#[must_use]
pub fn load_smb_from_cache(path: &str, cancelled: CancelCheck) -> Option<LoadedBook> {
    let (bytes, meta) = smb::read_cached_book(path)?;
    let book = loaded_from_bytes(bytes, Some(path.to_owned()), meta.mtime, cancelled);
    if book.error.is_some() {
        return None;
    }
    Some(book)
}

mod remote;
pub use remote::{accept, load_smb_online, revalidate_smb, PreparedBook};
