//! Selected-format acquisition; catalogue, credentials and payload have one source owner.

use super::{
    client::session::Session,
    error::Error,
    identity::Locator,
    metadata::{RawBook, Record},
};
use std::{sync::Arc, time::Duration};
use tokio::sync::watch;

/// Maximum compressed/original payload retained for one active remote book.
pub const MAX_BYTES: usize = 268_435_456;
/// Foreground transfer and parse deadline, including metadata validation.
pub const DEADLINE: Duration = Duration::from_secs(90);

/// Revalidate current metadata by UUID, not a possibly reused numeric server ID.
///
/// # Errors
/// Rejects unconfigured sources, changed identity, missing books and invalid metadata.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub async fn metadata(
    key: &Locator,
    libraries: &[crate::settings::LibraryDef],
) -> Result<(Session, Record), Error> {
    checked_metadata(key, libraries).await.map_err(|error| {
        // Read-only consumers historically treat changed identity as unavailable.
        if error == Error::IdentityChanged {
            Error::Missing
        } else {
            error
        }
    })
}

/// Revalidate metadata without conflating an identity conflict with HTTP absence.
///
/// # Errors
/// Reports source/account, transport, decoding and distinct identity failures.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) async fn checked_metadata(
    key: &Locator,
    libraries: &[crate::settings::LibraryDef],
) -> Result<(Session, Record), Error> {
    let uri = key.source.locator();
    let library = libraries
        .iter()
        .find(|lib| lib.uri == uri)
        .ok_or(Error::SourceChanged)?;
    let credentials =
        tokio::task::spawn_blocking(move || crate::library::creds::calibre::load(&uri))
            .await
            .map_err(|_| Error::Storage)??;
    let mut session = Session::new(key.source.base(), credentials.map(Arc::new))?;
    let id = key
        .uuid
        .clone()
        .unwrap_or_else(|| key.session_id.unwrap_or_default().to_string());
    let mut url = session.endpoint(&["ajax", "book", &id, key.source.library()])?;
    url.query_pairs_mut()
        .append_pair("category_urls", "false")
        .append_pair(
            "id_is_uuid",
            if key.uuid.is_some() { "true" } else { "false" },
        );
    let raw: RawBook = session.json(url, 2_097_152).await?;
    let id = raw
        .routing_id()
        .filter(|id| *id > 0)
        .ok_or(Error::Compatibility)?;
    let generation = key
        .logical
        .rsplit_once("/session/")
        .and_then(|(_, rest)| rest.split_once('/'))
        .and_then(|(generation, _)| generation.parse().ok())
        .unwrap_or(0);
    let mut record =
        super::metadata::record(&raw, id, &key.source, &session, library.id, generation)?;
    // Acquisition does not load localized language labels; do not advertise complete search coverage.
    record.apply_language_names(None);
    if record.identity.locator() != key.logical {
        return Err(Error::IdentityChanged);
    }
    Ok((session, record))
}

/// Download exactly one current supported format; HTML/JSON/auth bodies are rejected before parsing.
///
/// # Errors
/// Reports disappearing formats, bounded-transfer failures and incompatible payload types.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub async fn bytes(
    session: &mut Session,
    record: &Record,
    format: &str,
    progress: &watch::Sender<(u64, Option<u64>)>,
) -> Result<Arc<[u8]>, Error> {
    let selected = record
        .formats
        .iter()
        .find(|item| item.name == format && item.supported)
        .ok_or(Error::Missing)?;
    if selected.size.is_some_and(|size| size > MAX_BYTES as u64) {
        return Err(Error::Compatibility);
    }
    let url = selected.url.as_deref().ok_or(Error::Missing)?;
    #[cfg(feature = "perf_metrics")]
    let started = std::time::Instant::now();
    let (bytes, mime) = session
        .transfer(session.resolve(url)?, MAX_BYTES, DEADLINE, Some(progress))
        .await?;
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(512)])
        .trim_start()
        .to_ascii_lowercase();
    if bytes.is_empty()
        || matches!(
            mime.as_str(),
            "text/html" | "application/json" | "application/xhtml+xml"
        )
        || head.starts_with("<!doctype html")
        || head.starts_with("<html")
    {
        return Err(Error::Compatibility);
    }
    #[cfg(feature = "perf_metrics")]
    crate::perf_metrics::record(crate::perf_metrics::Event::InputRead {
        bytes: bytes.len(),
        duration_us: started.elapsed().as_micros(),
    });
    Ok(Arc::from(bytes))
}
