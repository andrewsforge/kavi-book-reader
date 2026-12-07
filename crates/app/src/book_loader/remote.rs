//! Side-effect-free remote preparation and current-owner publication.

use super::{creds_for, loaded_from_shared, LoadedBook};
use crate::library::backend::smb;
use ebook_engine::container::CancelCheck;
use smb::cache::{writer::Write, CachedBookMeta};
use std::sync::Arc;

/// Prepared content; persistent writes happen only after the UI accepts its owner.
pub struct PreparedBook {
    /// Parsed book or the existing parser error payload.
    pub book: LoadedBook,
    cache: Option<Write>,
    cover: Option<String>,
}

impl From<LoadedBook> for PreparedBook {
    fn from(book: LoadedBook) -> Self {
        Self {
            book,
            cache: None,
            cover: None,
        }
    }
}

fn prepare(
    path: &str,
    bytes: Vec<u8>,
    size: u64,
    mtime: u64,
    cancelled: CancelCheck,
) -> PreparedBook {
    let bytes: Arc<[u8]> = Arc::from(bytes);
    let book = loaded_from_shared(
        Arc::clone(&bytes),
        Some(path.to_owned()),
        mtime,
        cancelled,
        None,
    );
    let cover = book.reflow_doc().and_then(|doc| {
        ebook_engine::cover::cover_image(&doc).and_then(crate::library::thumb_data_url)
    });
    let cache = book.error.is_none().then_some(Write {
        bytes,
        meta: CachedBookMeta {
            path: path.to_owned(),
            size,
            mtime,
        },
    });
    PreparedBook { book, cache, cover }
}

/// Prepare a remote book after successful server/share/file access, without publishing it.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip(cancelled, libraries))
)]
pub async fn load_smb_online(
    path: &str,
    libraries: &[crate::settings::LibraryDef],
    cancelled: CancelCheck,
) -> Result<PreparedBook, String> {
    let creds = creds_for(path, libraries);
    let (size, mtime) = smb::fetch_meta(path, &creds).await?;
    let bytes = smb::download(path, &creds).await?;
    Ok(prepare(path, bytes, size, mtime, cancelled))
}

/// Prepare a changed cached book; offline/unchanged results leave the reader untouched.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip(cancelled, libraries))
)]
pub async fn revalidate_smb(
    path: &str,
    libraries: &[crate::settings::LibraryDef],
    cancelled: CancelCheck,
) -> Option<PreparedBook> {
    let (_, cached) = smb::cached_book(path)?;
    let creds = creds_for(path, libraries);
    let (size, mtime) = smb::fetch_meta(path, &creds).await.ok()?;
    if size == cached.size && mtime == cached.mtime {
        return None;
    }
    let bytes = smb::download(path, &creds).await.ok()?;
    let prepared = prepare(path, bytes, size, mtime, cancelled);
    prepared.book.error.is_none().then_some(prepared)
}

/// Apply accepted library metadata and return byte storage for enqueueing after publication.
/// Fixed books are recorded by the existing first-render success handler instead.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn accept(prepared: PreparedBook, record_open: bool) -> (LoadedBook, Option<Write>) {
    let PreparedBook { book, cache, cover } = prepared;
    if book.error.is_some() {
        return (book, None);
    }
    if let Some(path) = &book.path {
        if let Some(url) = cover {
            if let Some(mut entry) = crate::library::cache_get_any(path) {
                if entry.cover_url.as_deref() != Some(url.as_str()) {
                    entry.cover_url = Some(url);
                    crate::library::cache_put(&entry);
                }
            }
        }
        if record_open && book.is_reflow() {
            crate::library::touch_last_open(path);
        }
    }
    (book, cache)
}
