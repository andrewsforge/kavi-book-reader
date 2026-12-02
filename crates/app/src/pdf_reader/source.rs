//! Same-origin `PDF` bytes route for the webview.

use std::fmt::Write as _;
use std::sync::{Arc, Mutex};

static CURRENT_PDF: Mutex<Option<(String, Arc<[u8]>)>> = Mutex::new(None);
static LIB_PDF: Mutex<Option<(String, Arc<[u8]>)>> = Mutex::new(None);
static PENDING_PDF: Mutex<Option<(String, Arc<[u8]>)>> = Mutex::new(None);

const PDF_PREFIX: &str = "/kavi-pdf/";
// A distinct first segment (NOT a string-prefix of `kavi-pdf`) so the webview's
// asset-handler dispatch can never confuse it with the reader's `/kavi-pdf/` route.
const LIB_PDF_PREFIX: &str = "/kavi-libpdf/";
const PDF_SUFFIX: &str = ".pdf";

/// One staging route keeps validation independent of the active PDF byte owner.
pub struct PendingRoute(String);

impl Drop for PendingRoute {
    fn drop(&mut self) {
        if let Ok(mut slot) = PENDING_PDF.lock() {
            if slot.as_ref().is_some_and(|(id, _)| id == &self.0) {
                *slot = None;
            }
        }
    }
}

/// Register one generation-owned staging route, without replacing the displayed document.
///
/// # Errors
/// Rejects an unavailable staging lock. Dropping the lease clears only its own route.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn stage(id: String, bytes: Arc<[u8]>) -> Result<PendingRoute, String> {
    let mut slot = PENDING_PDF
        .lock()
        .map_err(|_| "PDF staging route is unavailable".to_owned())?;
    *slot = Some((id.clone(), bytes));
    drop(slot);
    Ok(PendingRoute(id))
}

/// Return a deterministic cache id for a book path.
///
/// The id is stable for the same path and contains only hexadecimal characters,
/// so it is safe as a segment in `/kavi-pdf/<cache-id>.pdf`.
#[must_use]
pub fn cache_id(path: &str) -> String {
    let mut out = String::with_capacity(path.len() * 2);
    for byte in path.as_bytes() {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// Build the same-origin `PDF` URL for a registered cache id.
#[must_use]
pub fn url(cache_id: &str) -> String {
    format!("/kavi-pdf/{cache_id}.pdf")
}

/// Build the library-enrichment `PDF` URL for a registered cache id.
#[allow(dead_code)]
#[must_use]
pub fn lib_url(cache_id: &str) -> String {
    format!("/kavi-libpdf/{cache_id}.pdf")
}

/// Register the current `PDF` bytes under a cache id.
///
/// One current book is enough for the reader process; registering a new book
/// replaces the previous route target.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip(bytes))
)]
pub fn register(id: String, bytes: Arc<[u8]>) {
    if let Ok(mut current) = CURRENT_PDF.lock() {
        *current = Some((id, bytes));
    }
}

/// Clear the current reader `PDF` route.
///
/// Use this when the visible book is closed so the asset handler stops exposing
/// stale bytes and drops the last reader-owned [`Arc`].
///
/// # Examples
///
/// ```ignore
/// pdf_reader::source::clear_current();
/// ```
///
/// # Errors
///
/// This function does not return errors. If the internal route lock is poisoned,
/// the stale route is left unchanged and a trace log is emitted in debug builds.
///
/// # Panics
///
/// This function does not panic.
#[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument)]
pub fn clear_current() {
    match CURRENT_PDF.lock() {
        Ok(mut current) => {
            *current = None;
        }
        Err(error) => {
            #[cfg(all(debug_assertions, feature = "trace_logs"))]
            tracing::warn!(%error, "pdf source: current route lock poisoned");
            #[cfg(not(all(debug_assertions, feature = "trace_logs")))]
            let _poisoned_lock = error;
        }
    }
}

/// Register library-enrichment `PDF` bytes under a cache id.
///
/// This slot is independent from the reader route, so library thumbnail work
/// cannot replace the currently opened document.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip(bytes))
)]
#[allow(dead_code)]
pub fn register_lib(id: String, bytes: Arc<[u8]>) {
    if let Ok(mut current) = LIB_PDF.lock() {
        *current = Some((id, bytes));
    }
}

/// Return the MIME type and bytes for a `/kavi-pdf/<cache-id>.pdf` request.
#[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument)]
#[must_use]
pub fn response(uri_path: &str) -> Option<(&'static str, Vec<u8>)> {
    let requested = uri_path
        .strip_prefix(PDF_PREFIX)?
        .strip_suffix(PDF_SUFFIX)?;
    let bytes = CURRENT_PDF
        .lock()
        .ok()
        .and_then(|slot| {
            slot.as_ref()
                .filter(|(id, _)| id == requested)
                .map(|(_, bytes)| Arc::clone(bytes))
        })
        .or_else(|| {
            PENDING_PDF.lock().ok().and_then(|slot| {
                slot.as_ref()
                    .filter(|(id, _)| id == requested)
                    .map(|(_, bytes)| Arc::clone(bytes))
            })
        })?;
    Some(("application/pdf", bytes.as_ref().to_vec()))
}

/// Return the MIME type and bytes for a `/kavi-libpdf/<cache-id>.pdf` request.
#[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument)]
#[must_use]
pub fn lib_response(uri_path: &str) -> Option<(&'static str, Vec<u8>)> {
    let requested = uri_path
        .strip_prefix(LIB_PDF_PREFIX)?
        .strip_suffix(PDF_SUFFIX)?;
    let current = LIB_PDF.lock().ok()?;
    let (id, bytes) = current.as_ref()?;
    if id != requested {
        return None;
    }
    let bytes = Arc::clone(bytes);
    drop(current);
    Some(("application/pdf", bytes.as_ref().to_vec()))
}
