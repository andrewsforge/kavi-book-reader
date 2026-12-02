//! Library URI backend "plugins" (P-010).
//!
//! Every library stores a mandatory URI (`file://…`, and in the future
//! `smb://…`, `webdav://…`); it is resolved to a local path ONLY by the
//! backend of its scheme — there must be no direct parsing of `file://`
//! across the code. The registry is static: a new scheme = a new
//! [`UriBackend`] implementation in `backend/` + a line in [`backend_for`].

pub mod calibre;
pub mod local;
pub mod smb;

use std::path::PathBuf;

/// A backend for a single URI scheme: a "plugin" for handling library paths.
///
/// `root_key` is the root of the PATH SPACE of cache entries: for a local
/// library it is the folder path (entries are file paths), for a network one
/// it is the canonical URI (entries are virtual `smb://…/file.fb2`).
/// `to_local_path` exists only for local schemes (fs scan); network ones are
/// scanned by their own client (P-011: no mirroring, always online).
pub trait UriBackend {
    /// The scheme without `://` (for example, `file`).
    fn scheme(&self) -> &'static str;
    /// Human-readable library name from the URI (the last path segment).
    fn display_name(&self, uri: &str) -> String;
    /// The root of the entry path space (`None` — the URI is not valid).
    fn root_key(&self, uri: &str) -> Option<String>;
    /// Local path to the root (local schemes only; network ones — `None`).
    fn to_local_path(&self, uri: &str) -> Option<PathBuf>;
}

/// Registry of backend plugins: a new scheme = an implementation + a line here.
const BACKENDS: &[&dyn UriBackend] = &[
    &local::LocalBackend,
    &smb::SmbBackend,
    &calibre::CalibreBackend,
];

/// The backend for a URI by its scheme; `None` — the scheme is not supported
/// (the library is shown as "unavailable", the scan does not start).
#[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument)]
#[must_use]
pub fn backend_for(uri: &str) -> Option<&'static dyn UriBackend> {
    let scheme = uri.split_once("://").map(|(s, _)| s)?;
    BACKENDS.iter().find(|b| b.scheme() == scheme).copied()
}

/// The root of the entry path space for a URI (via the scheme's backend):
/// local — the folder path, network — the canonical URI.
#[must_use]
pub fn uri_root(uri: &str) -> Option<String> {
    backend_for(uri)?.root_key(uri)
}

/// A cache entry path belongs to the `root` (segment boundary: `/a/b`
/// does not capture `/a/bc`; works for virtual `smb://…` too).
#[must_use]
pub fn path_under(root: &str, path: &str) -> bool {
    path == root
        || path
            .strip_prefix(root)
            .is_some_and(|rest| rest.starts_with('/'))
}

/// Library name for the UI: via the scheme's backend; for an unsupported
/// scheme — the URI itself.
#[must_use]
pub fn uri_display_name(uri: &str) -> String {
    backend_for(uri).map_or_else(|| uri.to_owned(), |b| b.display_name(uri))
}
