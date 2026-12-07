//! Opaque catalog allowlist; no client-supplied filesystem paths are accepted.

#[cfg(not(any(target_os = "android", target_os = "ios")))]
use dioxus::desktop::{use_asset_handler, wry};
#[cfg(any(target_os = "android", target_os = "ios"))]
use dioxus::mobile::{use_asset_handler, wry};
use std::fs::{File, Metadata};
use std::io::Read;
#[cfg(unix)]
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

pub(super) const MAX_FONT_BYTES: usize = 64 * 1024 * 1024;

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Identity {
    size: u64,
    modified: Option<std::time::SystemTime>,
    #[cfg(unix)]
    unix: (u64, u64, i64, i64),
}

impl Identity {
    fn from_metadata(metadata: &Metadata) -> Option<Self> {
        if !metadata.is_file() || metadata.len() == 0 || metadata.len() > MAX_FONT_BYTES as u64 {
            return None;
        }
        Some(Self {
            size: metadata.len(),
            modified: metadata.modified().ok(),
            #[cfg(unix)]
            unix: (
                metadata.dev(),
                metadata.ino(),
                metadata.ctime(),
                metadata.ctime_nsec(),
            ),
        })
    }

    pub(super) fn read(path: &Path) -> Option<Self> {
        if path.canonicalize().ok()? != path {
            return None;
        }
        Self::from_metadata(&std::fs::symlink_metadata(path).ok()?)
    }
}

pub(super) enum Resource {
    File {
        path: PathBuf,
        index: u32,
        identity: Identity,
    },
    Embedded(&'static [u8]),
}

/// Register a bounded font IO route in the App's asset-handler scope.
#[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument)]
pub fn install() {
    use_asset_handler("kavi-font", move |request, responder| {
        let path = request.uri().path().to_owned();
        dioxus::prelude::spawn(async move {
            static READERS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(4);
            let Ok(permit) = READERS.acquire().await else {
                return;
            };
            let result = tokio::task::spawn_blocking(move || font_asset_response(&path)).await;
            drop(permit);
            let resp = match result {
                Ok(Some((mime, bytes))) => wry::http::Response::builder()
                    .header("Content-Type", mime)
                    .header("Cache-Control", "no-store")
                    .body(bytes),
                Ok(None) => wry::http::Response::builder().status(404).body(Vec::new()),
                Err(error) => wry::http::Response::builder()
                    .status(500)
                    .body(error.to_string().into_bytes()),
            };
            responder.respond(resp.unwrap_or_default());
        });
    });
}

/// Read one explicitly cataloged face. Call from a blocking worker, not the UI.
/// Changed/unreadable files are rejected until restart, never served as old bytes.
/// The opened handle and post-read metadata must match the captured identity.
#[must_use]
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn font_asset_response(url_path: &str) -> Option<(&'static str, Vec<u8>)> {
    let key = url_path.strip_prefix("/kavi-font/")?;
    let resource = super::CATALOG.get()?.resources.get(key)?;
    let bytes = read_resource(resource);
    #[cfg(feature = "perf_metrics")]
    crate::perf_metrics::record(crate::perf_metrics::Event::FontResource {
        identity: key.into(),
        bytes: bytes.as_ref().map_or(0, Vec::len),
        outcome: if bytes.is_some() {
            "served"
        } else {
            "unavailable"
        },
    });
    let bytes = bytes?;
    // Keep the evidence of this exact reply for the residual font proof.
    // The reply itself never depends on the evidence state.
    super::proof::replied(key, &bytes);
    Some((
        if bytes.starts_with(b"OTTO") {
            "font/otf"
        } else {
            "font/ttf"
        },
        bytes,
    ))
}

pub(super) fn read_resource(resource: &Resource) -> Option<Vec<u8>> {
    Some(match resource {
        Resource::Embedded(bytes) => bytes.to_vec(),
        Resource::File {
            path,
            index,
            identity,
        } => {
            if Identity::read(path).as_ref() != Some(identity) {
                return None;
            }
            let mut file = File::open(path).ok()?;
            if Identity::from_metadata(&file.metadata().ok()?).as_ref() != Some(identity) {
                return None;
            }
            let mut bytes = Vec::with_capacity(usize::try_from(identity.size).ok()?);
            file.by_ref()
                .take(MAX_FONT_BYTES as u64 + 1)
                .read_to_end(&mut bytes)
                .ok()?;
            if bytes.len() as u64 != identity.size
                || Identity::from_metadata(&file.metadata().ok()?).as_ref() != Some(identity)
            {
                return None;
            }
            super::sfnt::extract(bytes, *index)?
        }
    })
}
