//! Bounded identity-encoded metadata bodies; APK bytes never enter this path.

use super::super::error::Error;
use reqwest::{header, Response};

/// Consume a successful response with both declared and observed size limits.
///
/// # Errors
/// Rejects oversized/compressed bodies, unexpected metadata MIME and transport failure.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) async fn read(
    response: &mut Response,
    maximum: usize,
    artifact: bool,
) -> Result<Vec<u8>, Error> {
    if response
        .content_length()
        .is_some_and(|value| value > maximum as u64)
    {
        return Err(Error::ResponseTooLarge);
    }
    if response
        .headers()
        .get(header::CONTENT_ENCODING)
        .is_some_and(|value| value != "identity")
    {
        return Err(Error::InvalidResponse);
    }
    if !artifact {
        let mime = response
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.split(';').next());
        if !mime.is_some_and(|value| {
            value.trim().eq_ignore_ascii_case("application/json")
                || value
                    .trim()
                    .eq_ignore_ascii_case("application/vnd.github+json")
        }) {
            return Err(Error::InvalidResponse);
        }
    }
    let mut bytes = Vec::with_capacity(4096.min(maximum));
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|error| super::transport_error(&error))?
    {
        if bytes.len().saturating_add(chunk.len()) > maximum {
            return Err(Error::ResponseTooLarge);
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}
