//! Local `file://` backend — the only scheme of the first iteration (P-010).

#[cfg(unix)]
use std::os::unix::fs::MetadataExt as _;
use std::path::PathBuf;

use super::UriBackend;

/// Local identity retained between confirmation and single-file removal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Identity {
    size: u64,
    modified: std::time::SystemTime,
    #[cfg(unix)]
    device: u64,
    #[cfg(unix)]
    inode: u64,
}

/// Inspect a regular file whose canonical parent remains inside its library root.
///
/// # Errors
/// Rejects roots, symlinks, escaped parents and changed indexed metadata.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn capture(
    target: &crate::library::delete::Target,
) -> Result<Option<Identity>, crate::library::delete::Error> {
    use crate::library::delete::Error;
    let path = std::path::Path::new(&target.path);
    if !path.is_absolute()
        || path
            .components()
            .any(|part| matches!(part, std::path::Component::ParentDir))
    {
        return Err(Error::Invalid);
    }
    let root = match std::fs::canonicalize(&target.root) {
        Ok(root) => root,
        Err(error) => return Err(Error::Source(error.to_string())),
    };
    let parent = match std::fs::canonicalize(path.parent().ok_or(Error::Invalid)?) {
        Ok(parent) => parent,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(Error::Source(error.to_string())),
    };
    if !parent.starts_with(&root) || path == root {
        return Err(Error::Invalid);
    }
    let metadata = match std::fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(Error::Source(error.to_string())),
    };
    if !metadata.file_type().is_file() {
        return Err(Error::Invalid);
    }
    let modified = metadata
        .modified()
        .map_err(|error| Error::Source(error.to_string()))?;
    let mtime = modified
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|error| Error::Source(error.to_string()))?
        .as_secs();
    if metadata.len() != target.size || mtime != target.mtime {
        return Err(Error::Changed);
    }
    Ok(Some(Identity {
        size: metadata.len(),
        modified,
        #[cfg(unix)]
        device: metadata.dev(),
        #[cfg(unix)]
        inode: metadata.ino(),
    }))
}

/// Unlink only an unchanged captured file; confirmed absence needs no unlink.
///
/// # Errors
/// Rejects replacements observed by the identity recheck, unsafe paths and I/O failures.
/// The OS path-based unlink is not atomic with the metadata recheck; an external
/// rename in that final gap cannot be excluded by this portable API.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn remove(
    target: &crate::library::delete::Target,
) -> Result<(), crate::library::delete::Error> {
    use crate::library::delete::{Error, Snapshot};
    let Some(current) = capture(target)? else {
        return Ok(());
    };
    if target.snapshot != Snapshot::Local(current) {
        return Err(Error::Changed);
    }
    std::fs::remove_file(&target.path).map_err(|error| Error::Source(error.to_string()))
}

/// `file://{absolute path}`: the path is written by the app as-is
/// (percent-encoding is not used — a separate iteration together
/// with the network schemes).
pub struct LocalBackend;

impl UriBackend for LocalBackend {
    fn scheme(&self) -> &'static str {
        "file"
    }

    fn display_name(&self, uri: &str) -> String {
        self.to_local_path(uri)
            .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
            .unwrap_or_else(|| uri.to_owned())
    }

    fn root_key(&self, uri: &str) -> Option<String> {
        self.to_local_path(uri)
            .map(|p| p.to_string_lossy().into_owned())
    }

    fn to_local_path(&self, uri: &str) -> Option<PathBuf> {
        let path = uri.strip_prefix("file://")?;
        if path.is_empty() {
            return None;
        }
        Some(PathBuf::from(path))
    }
}

/// Build a `file://` URI from a local path (canonicalized by the caller).
#[must_use]
pub fn uri_from_path(path: &str) -> String {
    format!("file://{path}")
}
