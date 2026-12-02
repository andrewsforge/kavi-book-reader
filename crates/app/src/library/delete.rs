//! Captured single-book deletion, without catalog scans or root invalidation.

use super::{backend, BookEntry, TABLE};
use crate::settings::LibraryDef;
use redb::ReadableTable;

/// A captured catalog identity and its containing configured source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    /// Full catalog key, unchanged by shelf or configuration switches.
    pub path: String,
    /// Display title captured for confirmation.
    pub title: String,
    /// Resolved containing root in the backend's path space.
    pub root: String,
    /// Configured source URI used only for the initial native operation.
    pub uri: String,
    /// Indexed byte length required by source and catalog preflight.
    pub size: u64,
    /// Indexed Unix modification seconds required by preflight.
    pub mtime: u64,
    /// Native identity captured before destructive confirmation.
    pub snapshot: Snapshot,
}

/// Native identity captured before asking for destructive confirmation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Snapshot {
    Absent,
    Local(backend::local::Identity),
    Remote(backend::smb::delete::Identity),
}

/// A handled deletion failure; source uncertainty is never reported as success.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    Invalid,
    Changed,
    Busy,
    Source(String),
    Storage(String),
    Uncertain,
}

/// Explicit confirmation/mutation phases shared by the App owner and its presentation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Inspecting,
    Ready,
    Removing,
    Cleaning,
    SourceFailed,
    CleanupFailed,
    Uncertain,
}

impl Phase {
    ebook_engine::traceable_const! {
    /// An irreversible operation is currently running.
    #[must_use]
    #[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument)]
    pub fn busy(self) -> bool { matches!(self, Self::Removing | Self::Cleaning) }
    }

    ebook_engine::traceable_const! {
    /// Source absence has been verified; retry must perform cleanup only.
    #[must_use]
    #[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument)]
    pub fn gone(self) -> bool { matches!(self, Self::Cleaning | Self::CleanupFailed) }
    }

    ebook_engine::traceable_const! {
    /// Dismissal must not release a destructive or unresolved captured operation.
    #[must_use]
    #[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument)]
    pub fn locked(self) -> bool { self.busy() || self.gone() || matches!(self, Self::Uncertain) }
    }
}

impl Error {
    /// Localized public message; native details stay out of the confirmation UI.
    #[must_use]
    #[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument)]
    pub fn message(&self) -> String {
        crate::i18n::tr(match self {
            Self::Invalid => "lib.delete.invalid",
            Self::Changed => "lib.delete.changed",
            Self::Busy => "lib.delete.scanning",
            Self::Source(_) => "lib.delete.source_failed",
            Self::Storage(_) => "lib.delete.cleanup_failed",
            Self::Uncertain => "lib.delete.uncertain",
        })
    }
}

/// Capture a configured source and its current native identity on a worker.
///
/// # Errors
/// Rejects roots, traversal, changed metadata, unsupported sources and I/O failures.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub async fn capture(entry: &BookEntry, libraries: &[LibraryDef]) -> Result<Target, Error> {
    if backend::calibre::is_locator(&entry.path) {
        return Err(Error::Invalid);
    }
    let (uri, root) = libraries
        .iter()
        .filter_map(|lib| backend::uri_root(&lib.uri).map(|root| (lib, root)))
        .filter(|(_, root)| root != &entry.path && backend::path_under(root, &entry.path))
        .max_by_key(|(lib, root)| (lib.id == entry.library_id, root.len()))
        .map(|(lib, root)| (lib.uri.clone(), root))
        .ok_or(Error::Invalid)?;
    let mut target = Target {
        path: entry.path.clone(),
        title: entry.title.clone(),
        root,
        uri,
        size: entry.size,
        mtime: entry.mtime,
        snapshot: Snapshot::Absent,
    };
    target.snapshot = inspect(target.clone()).await?;
    Ok(target)
}

async fn inspect(target: Target) -> Result<Snapshot, Error> {
    tokio::task::spawn_blocking(move || {
        if target.path.starts_with("smb://") {
            network(async move { Box::pin(backend::smb::delete::capture(&target)).await })
        } else {
            backend::local::capture(&target)
                .map(|identity| identity.map_or(Snapshot::Absent, Snapshot::Local))
        }
    })
    .await
    .map_err(|error| Error::Source(error.to_string()))?
}

fn network<T>(operation: impl std::future::Future<Output = Result<T, Error>>) -> Result<T, Error> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| Error::Source(error.to_string()))?
        .block_on(operation)
}

/// Preflight the exact catalog row before deleting its physical source.
///
/// # Errors
/// Returns an error for unavailable storage or a replaced catalog entry.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub async fn preflight(target: &Target) -> Result<(), Error> {
    if backend::calibre::is_locator(&target.path) || backend::calibre::is_locator(&target.uri) {
        return Err(Error::Invalid);
    }
    let target = target.clone(); // The blocking transaction owns this captured identity.
    tokio::task::spawn_blocking(move || {
        let db = super::database().map_err(storage)?;
        let write = db.begin_write().map_err(storage)?;
        {
            let table = write.open_table(TABLE).map_err(storage)?;
            let row = table.get(target.path.as_str()).map_err(storage)?;
            if let Some(row) = row {
                let entry: BookEntry = serde_json::from_str(row.value()).map_err(storage)?;
                if entry.path != target.path
                    || entry.size != target.size
                    || entry.mtime != target.mtime
                {
                    return Err(Error::Changed);
                }
            }
        }
        write.commit().map_err(storage)
    })
    .await
    .map_err(storage)?
}

/// Remove only the captured source, treating verified absence as already removed.
///
/// # Errors
/// Rejects a replacement and reports native permission/network/disposal failures.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub async fn remove_source(target: &Target) -> Result<(), Error> {
    if backend::calibre::is_locator(&target.path) || backend::calibre::is_locator(&target.uri) {
        return Err(Error::Invalid);
    }
    let target = target.clone(); // Source I/O must not borrow a UI-owned signal.
    tokio::task::spawn_blocking(move || {
        if target.path.starts_with("smb://") {
            network(async move { Box::pin(backend::smb::delete::remove(&target)).await })
        } else {
            backend::local::remove(&target)
        }
    })
    .await
    .map_err(|error| Error::Source(error.to_string()))?
}

/// Finish ordered history/cache cleanup, then remove one catalog key.
///
/// # Errors
/// Reports partial cleanup failure. Retrying this method never unlinks a file.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub async fn cleanup(target: &Target) -> Result<(), Error> {
    if backend::calibre::is_locator(&target.path) || backend::calibre::is_locator(&target.uri) {
        return Err(Error::Invalid);
    }
    let path = target.path.clone();
    tokio::task::spawn_blocking(move || {
        crate::history::writer::forget(&path).map_err(storage)?;
        if path.starts_with("smb://") {
            backend::smb::cache::writer::forget(&path).map_err(storage)?;
        }
        let db = super::database().map_err(storage)?;
        let write = db.begin_write().map_err(storage)?;
        #[cfg(feature = "perf_metrics")]
        let removed;
        {
            let mut table = write.open_table(TABLE).map_err(storage)?;
            #[cfg(feature = "perf_metrics")]
            {
                removed = table.remove(path.as_str()).map_err(storage)?.is_some();
            }
            #[cfg(not(feature = "perf_metrics"))]
            table.remove(path.as_str()).map_err(storage)?;
        }
        write.commit().map_err(storage)?;
        #[cfg(feature = "perf_metrics")]
        crate::perf_metrics::record(crate::perf_metrics::Event::LibraryCatalog {
            operation: "remove",
            rows: u64::from(removed),
        });
        Ok(())
    })
    .await
    .map_err(storage)?
}

fn storage(error: impl std::fmt::Display) -> Error {
    Error::Storage(error.to_string())
}
