//! Bounded, cancellation-safe library discovery; no catalogue or book acquisition.

use serde::Deserialize;
use std::{collections::BTreeMap, sync::Arc, time::Duration};
use tokio::sync::Semaphore;

pub mod session;
use super::error::Error;
use crate::library::creds::calibre::Credentials;
use session::Session;

const MAX_BYTES: usize = 131_072;
const MAX_LIBRARIES: usize = 512;
static PROBES: Semaphore = Semaphore::const_new(2);

/// One permitted library returned by the server; names remain untrusted display text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Library {
    /// Server identifier used in subsequent Calibre requests.
    pub id: String,
    /// Human-readable library name.
    pub name: String,
}

/// A verified base and its permitted libraries; never contains credentials.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Discovery {
    /// Verified HTTPS or HTTP base URL/prefix chosen by connection discovery.
    pub base: String,
    /// Complete bounded library-info map for the current account.
    pub libraries: Vec<Library>,
    /// Server default when permitted; otherwise the first permitted identifier.
    pub default_library: String,
}

#[derive(Deserialize)]
struct LibraryInfo {
    library_map: BTreeMap<String, String>,
    default_library: Option<String>,
}

/// Discover libraries over HTTPS first, falling back to HTTP only on transport failure.
/// Credentials never enter ordinary configuration; authentication failures do not downgrade.
///
/// # Errors
/// Reports address/auth/access/transport and typed metadata failures.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub async fn discover(base: &str, credentials: Option<&Credentials>) -> Result<Discovery, Error> {
    let candidates = super::source::probe_urls(base)?;
    if let Some(credentials) = credentials {
        credentials.validate()?;
    }
    let operation = async {
        let _permit = PROBES.acquire().await.map_err(|_| Error::Connection)?;
        let mut last_error = Error::Connection;
        for candidate in candidates {
            let result = tokio::time::timeout(
                Duration::from_secs(12),
                discover_at(candidate.as_str(), credentials),
            )
            .await
            .unwrap_or(Err(Error::Timeout));
            match result {
                Err(error @ (Error::Connection | Error::Timeout)) => last_error = error,
                result => return result,
            }
        }
        Err(last_error)
    };
    tokio::time::timeout(Duration::from_secs(28), operation)
        .await
        .map_err(|_| Error::Timeout)?
}

async fn discover_at(base: &str, credentials: Option<&Credentials>) -> Result<Discovery, Error> {
    // The short discovery call owns its account snapshot independently of editable form signals.
    let mut session = Session::new(base, credentials.cloned().map(Arc::new))?;
    let url = session.endpoint(&["ajax", "library-info"])?;
    let info: LibraryInfo = session.json(url, MAX_BYTES).await?;
    if info.library_map.is_empty() || info.library_map.len() > MAX_LIBRARIES {
        return Err(Error::Compatibility);
    }
    let mut libraries = Vec::with_capacity(info.library_map.len());
    for (id, name) in info.library_map {
        if id.trim().is_empty()
            || id.len() > 256
            || name.len() > 1024
            || id.chars().any(char::is_control)
            || name.chars().any(char::is_control)
        {
            return Err(Error::Compatibility);
        }
        libraries.push(Library { id, name });
    }
    let default_library = info
        .default_library
        .filter(|id| libraries.iter().any(|lib| &lib.id == id))
        .unwrap_or_else(|| libraries[0].id.clone());
    Ok(Discovery {
        base: super::source::base_url(base)?.to_string(),
        libraries,
        default_library,
    })
}
