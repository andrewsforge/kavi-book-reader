//! Shared lazy ZIP access for EPUB, FB3 and `FB2Zip`.
//! The ZIP library owns archive parsing; member bytes are decoded only on demand.

mod entry;

use std::collections::BTreeMap;
use std::io::{self, Cursor, Read};
use std::sync::{Arc, Mutex};

use crate::encoding;
use entry::Entry;

/// A thread-safe checkpoint returning true when this opening is obsolete.
/// Cancellation invalidates the opening; a cancelled container is not resumable.
pub type CancelCheck = Arc<dyn Fn() -> bool + Send + Sync>;

/// One ZIP reader and a lexicographically ordered, per-entry byte/error cache.
///
/// Retains the original Send + Sync contract: concurrent reads serialize access
/// to the ZIP cursor, while completed member buffers remain immutable.
pub struct Container {
    archive: Mutex<zip::ZipArchive<Cursor<Arc<[u8]>>>>,
    files: BTreeMap<String, Entry>,
    cancelled: Option<CancelCheck>,
}

impl Container {
    /// Index a ZIP archive without decompressing member contents.
    /// Copies compressed input to keep the lifetime-free owned API; use
    /// [`Self::open_shared`] to reuse already-owned compressed storage.
    ///
    /// # Errors
    /// Returns a ZIP metadata error. Member read errors are deferred to [`Self::read`].
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn open(bytes: &[u8]) -> zip::result::ZipResult<Self> {
        Self::open_shared(Arc::from(bytes), None)
    }

    /// Index shared archive bytes without copying their compressed storage.
    /// Checkpoints run between metadata entries and bounded decompression chunks.
    ///
    /// # Errors
    /// Returns a metadata error or an interrupted I/O error on cancellation.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn open_shared(
        bytes: Arc<[u8]>,
        cancelled: Option<CancelCheck>,
    ) -> zip::result::ZipResult<Self> {
        check(cancelled.as_ref())?;
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes))?;
        #[cfg(all(debug_assertions, feature = "trace_logs"))]
        tracing::debug!(entries = archive.len(), "ZIP directory opened");
        let mut files = BTreeMap::new();
        for index in 0..archive.len() {
            check(cancelled.as_ref())?;
            // Raw access uses central-directory metadata without a decoder. Keep
            // the existing exclusion of directories and symlinks via zip's API.
            let file = archive.by_index_raw(index)?;
            if file.is_file() {
                files.insert(file.name().to_owned(), Entry::new(index));
            }
        }
        Ok(Self {
            archive: Mutex::new(archive),
            files,
            cancelled,
        })
    }

    /// Read one member, caching either its complete bytes or its read error.
    /// A leading slash is ignored, as in the original container API.
    ///
    /// # Errors
    /// Returns decompression, CRC, reader-lock or cancellation failures.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip(self))
    )]
    pub fn read(&self, path: &str) -> io::Result<Option<&[u8]>> {
        self.check_cancelled()?;
        let entry = self.files.get(path.trim_start_matches('/'));
        #[cfg(all(debug_assertions, feature = "trace_logs"))]
        tracing::trace!(path, cached = ?entry.map(Entry::cached), "ZIP entry requested");
        entry
            .map(|entry| entry.read(|| self.inflate(entry.index, path)))
            .transpose()
    }

    /// Decode cached member bytes on each call using the existing encoding detector.
    ///
    /// # Errors
    /// Propagates the errors from [`Self::read`].
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip(self))
    )]
    pub fn read_str(&self, path: &str) -> io::Result<Option<String>> {
        let text = self.read(path)?.map(|bytes| encoding::decode(bytes).0);
        self.check_cancelled()?;
        Ok(text)
    }

    /// Legacy optional byte access. Use [`Self::read`] when failure must propagate.
    /// Returns None for missing members, cancellation and read/CRC failures.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip(self))
    )]
    pub fn get(&self, path: &str) -> Option<&[u8]> {
        self.read(path).ok().flatten()
    }

    /// Legacy optional text access. Use [`Self::read_str`] to retain read errors.
    /// Returns None for missing members, cancellation and read/CRC failures.
    #[must_use]
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip(self))
    )]
    pub fn get_str(&self, path: &str) -> Option<String> {
        self.read_str(path).ok().flatten()
    }

    /// Check the index without inflating the member.
    #[must_use]
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip(self))
    )]
    pub fn contains(&self, path: &str) -> bool {
        self.files.contains_key(path.trim_start_matches('/'))
    }

    /// Indexed regular-file names in the same `BTreeMap` order as before.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.files.keys().map(String::as_str)
    }

    /// Check ownership between parser entries; XML parsing itself is not interrupted.
    ///
    /// # Errors
    /// Returns an interrupted I/O error if the captured opening was cancelled.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn check_cancelled(&self) -> io::Result<()> {
        check(self.cancelled.as_ref())
    }

    fn inflate(&self, index: usize, _path: &str) -> io::Result<Vec<u8>> {
        let mut archive = self
            .archive
            .lock()
            .map_err(|_| io::Error::other("ZIP reader lock poisoned"))?;
        self.check_cancelled()?;
        let mut file = archive.by_index(index).map_err(io::Error::from)?;
        let mut bytes = Vec::new();
        loop {
            let checkpoint = check(self.cancelled.as_ref());
            #[cfg(all(debug_assertions, feature = "trace_logs"))]
            if checkpoint.is_err() {
                tracing::debug!(path = _path, bytes = bytes.len(), "ZIP entry cancelled");
            }
            checkpoint?;
            // Do not reserve from untrusted advertised sizes. Reading through EOF
            // also forces the ZIP library's CRC check, including exact chunk multiples.
            if file.by_ref().take(64 * 1024).read_to_end(&mut bytes)? == 0 {
                break;
            }
        }
        drop(file);
        drop(archive);
        #[cfg(all(debug_assertions, feature = "trace_logs"))]
        tracing::trace!(path = _path, bytes = bytes.len(), "ZIP entry inflated");
        Ok(bytes)
    }
}

fn check(cancelled: Option<&CancelCheck>) -> io::Result<()> {
    if cancelled.is_some_and(|cancelled| cancelled()) {
        Err(io::Error::new(
            io::ErrorKind::Interrupted,
            "Book opening cancelled",
        ))
    } else {
        Ok(())
    }
}

/// Join a base directory and a relative path (handling `.` and `..`).
#[must_use]
pub fn resolve(base_dir: &str, rel: &str) -> String {
    let mut parts: Vec<&str> = base_dir.split('/').filter(|s| !s.is_empty()).collect();
    for seg in rel.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            s => parts.push(s),
        }
    }
    parts.join("/")
}

/// The directory containing the file `path` (without a trailing slash).
#[must_use]
pub fn dir_of(path: &str) -> String {
    path.rfind('/')
        .map_or_else(String::new, |i| path[..i].to_string())
}
