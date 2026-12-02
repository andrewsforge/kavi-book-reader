//! Concrete Calibre sources, bounded catalogue reads and explicitly confirmed book deletion.

pub mod auth;
pub mod catalogue;
pub mod categories;
pub mod client;
pub mod covers;
pub mod deletion;
pub mod download;
pub mod error;
pub mod identity;
pub mod metadata;
pub mod source;
pub mod tags;

use super::UriBackend;
use source::Source;
use std::path::PathBuf;

/// URI registry entry for secret-free Calibre locators.
pub struct CalibreBackend;

/// Recognize only the source-owned scheme, including nonpersistent book locators.
#[must_use]
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn is_locator(value: &str) -> bool {
    value
        .split_once("://")
        .is_some_and(|(scheme, _)| scheme.eq_ignore_ascii_case("calibre"))
}

impl UriBackend for CalibreBackend {
    fn scheme(&self) -> &'static str {
        "calibre"
    }

    fn display_name(&self, uri: &str) -> String {
        Source::parse(uri).map_or_else(|_| "Calibre".to_owned(), |source| source.host().to_owned())
    }

    fn root_key(&self, uri: &str) -> Option<String> {
        Source::parse(uri).ok().map(|source| source.locator())
    }

    fn to_local_path(&self, _uri: &str) -> Option<PathBuf> {
        None
    }
}
