//! The single last-remote-book cache. Content I/O runs only on workers.

pub mod writer;

use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

static CACHE_LOCK: Mutex<()> = Mutex::new(());
// Startup may use the existing best-effort disk slot; failed overwrites invalidate it live.
static AVAILABLE: AtomicBool = AtomicBool::new(true);

/// Metadata of a cached book.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct CachedBookMeta {
    /// The book's virtual smb path.
    pub path: String,
    pub size: u64,
    pub mtime: u64,
}

fn book_cache_dir() -> Option<PathBuf> {
    let dir = crate::settings::profile_dir()?.join("smb-book-cache");
    std::fs::create_dir_all(&dir).ok()?;
    Some(dir)
}

/// Metadata-only worker hint, never proof that matching content can be read.
#[must_use]
#[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument)]
pub fn cached_book(virt_path: &str) -> Option<(PathBuf, CachedBookMeta)> {
    cache_entry(virt_path)
}

fn cache_entry(virt_path: &str) -> Option<(PathBuf, CachedBookMeta)> {
    if !AVAILABLE.load(Ordering::Acquire) {
        #[cfg(all(debug_assertions, feature = "trace_logs"))]
        tracing::debug!(path = virt_path, "Remote cache unavailable");
        return None;
    }
    let dir = book_cache_dir()?;
    let meta: CachedBookMeta =
        serde_json::from_str(&std::fs::read_to_string(dir.join("meta.json")).ok()?).ok()?;
    if meta.path != virt_path {
        return None;
    }
    let file = dir.join("book.bin");
    (file.exists() && AVAILABLE.load(Ordering::Acquire)).then_some((file, meta))
}

/// Read matching metadata and bytes on a worker under the same cache lock as storage.
#[must_use]
#[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument)]
pub fn read_cached_book(virt_path: &str) -> Option<(Vec<u8>, CachedBookMeta)> {
    // An absent/replacing slot is a miss; a hint must be revalidated under the lock.
    cache_entry(virt_path)?;
    let _guard = CACHE_LOCK.lock().ok()?;
    let (file, meta) = cache_entry(virt_path)?;
    let bytes = std::fs::read(file).ok()?;
    #[cfg(all(debug_assertions, feature = "trace_logs"))]
    tracing::debug!(path = virt_path, bytes = bytes.len(), "Remote cache read");
    Some((bytes, meta))
}

/// Replace the single slot; any failed attempt leaves it unavailable to live readers.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
fn store_book(meta: &CachedBookMeta, bytes: &[u8]) -> io::Result<()> {
    let _guard = CACHE_LOCK
        .lock()
        .map_err(|_| io::Error::other("Cache lock poisoned"))?;
    AVAILABLE.store(false, Ordering::Release);
    let dir = book_cache_dir().ok_or_else(|| io::Error::other("Cache directory unavailable"))?;
    let metadata = dir.join("meta.json");
    // Invalidate the old identity before overwriting its bytes; no crash-recovery guarantee.
    match std::fs::remove_file(&metadata) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    std::fs::write(dir.join("book.bin"), bytes)?;
    std::fs::write(metadata, serde_json::to_vec(meta)?)?;
    AVAILABLE.store(true, Ordering::Release);
    Ok(())
}

fn forget_book(path: &str) -> io::Result<()> {
    let _guard = CACHE_LOCK
        .lock()
        .map_err(|_| io::Error::other("Cache lock poisoned"))?;
    let dir = crate::settings::profile_dir()
        .ok_or_else(|| io::Error::other("Cache profile unavailable"))?
        .join("smb-book-cache");
    let metadata = match std::fs::read(dir.join("meta.json")) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    let meta: CachedBookMeta = serde_json::from_slice(&metadata).map_err(io::Error::other)?;
    if meta.path != path {
        return Ok(());
    }
    AVAILABLE.store(false, Ordering::Release);
    match std::fs::remove_file(dir.join("book.bin")) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    // Retain the matching identity until byte removal succeeds, so retry stays keyed.
    std::fs::remove_file(dir.join("meta.json"))
}
