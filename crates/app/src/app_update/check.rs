//! One bounded discovery operation; automatic/manual admission belongs to its caller.

use super::{
    error::Error,
    http::{Client, Reply},
    release::Release,
    state::cache::Cache,
};
use reqwest::StatusCode;

/// A successful comparison or a truthful service-access outcome, never an installer state.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[cfg_attr(feature = "perf_metrics", derive(serde::Serialize))]
#[cfg_attr(feature = "perf_metrics", serde(rename_all = "snake_case"))]
pub(super) enum Status {
    /// A valid stable release has the actual installed version code.
    Current,
    /// A valid stable release has a greater version code.
    Newer,
    /// Anonymous access cannot obtain a published release from the fixed source.
    Unavailable,
    /// The server forbids another request before the returned cooldown.
    Throttled,
}

/// Validated discovery facts, acknowledged only after the storage owner accepts them.
pub(super) struct Fetched {
    /// Comparison/access result, not a string inferred from HTTP errors.
    pub status: Status,
    /// Complete validated metadata paired with its validator, if discovery succeeded.
    pub cache: Option<Cache>,
    /// Whether a conditional response revalidated the saved representation.
    pub reused: bool,
    /// Absolute server-imposed limit, including exhausted budget on a successful reply.
    pub cooldown_ms: Option<u64>,
}

/// Discover a release through at most two latest requests and one checksum chain.
///
/// The application owner awaits the parser worker even if its UI caller disappears.
/// A 304 never means current by itself. Unusable cache permits one unconditional
/// recovery request only when server limits still permit it.
///
/// # Errors
/// Returns bounded transport, metadata, parser or stale-release failures.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) async fn fetch(
    client: &mut Client,
    installed: u64,
    mut cache: Option<Cache>,
) -> Result<Fetched, Error> {
    if cache
        .as_ref()
        .is_some_and(|value| value.validate().is_err())
    {
        cache = None;
    }
    let mut recovery = false;
    loop {
        let etag = if recovery {
            None
        } else {
            cache.as_ref().and_then(|value| value.etag.as_deref())
        };
        let reply = client.latest(etag).await?;
        if reply.status == StatusCode::NOT_MODIFIED {
            if !recovery {
                if let Some(value) = cache.take().filter(|value| value.etag.is_some()) {
                    if reply.etag.as_ref().is_some_and(|etag| {
                        !value.etag.as_ref().is_some_and(|cached| {
                            etag.strip_prefix("W/").unwrap_or(etag)
                                == cached.strip_prefix("W/").unwrap_or(cached)
                        })
                    }) {
                        return Err(Error::InvalidRelease);
                    }
                    client.ensure_current()?;
                    return complete(value, installed, true, reply.cooldown_ms);
                }
            }
            if reply.cooldown_ms.is_some() {
                return blocked(&reply);
            }
            if recovery {
                return Err(Error::InvalidResponse);
            }
            recovery = true;
            continue;
        }
        if reply.status != StatusCode::OK {
            return blocked(&reply);
        }
        let etag = reply.etag;
        let cooldown_ms = reply.cooldown_ms;
        let release = tokio::task::spawn_blocking(move || Release::decode(&reply.bytes, installed))
            .await
            .map_err(|_| Error::Worker)??;
        let checksums = if let Some(asset) = &release.checksums {
            if cooldown_ms.is_some() {
                return Ok(Fetched {
                    status: Status::Throttled,
                    cache: None,
                    reused: false,
                    cooldown_ms,
                });
            }
            client.ensure_current()?;
            let response = client.checksums(asset.id).await?;
            if response.status != StatusCode::OK {
                return blocked(&response);
            }
            Some(response)
        } else {
            None
        };
        let cooldown_ms = cooldown_ms.max(checksums.as_ref().and_then(|value| value.cooldown_ms));
        let cache = tokio::task::spawn_blocking(move || {
            release.finish(checksums.as_ref().map(|value| value.bytes.as_slice()), etag)
        })
        .await
        .map_err(|_| Error::Worker)??;
        client.ensure_current()?;
        return complete(cache, installed, false, cooldown_ms);
    }
}

fn complete(
    cache: Cache,
    installed: u64,
    reused: bool,
    cooldown_ms: Option<u64>,
) -> Result<Fetched, Error> {
    let status = match cache.candidate.version_code.cmp(&installed) {
        std::cmp::Ordering::Less => return Err(Error::StaleRelease),
        std::cmp::Ordering::Equal => Status::Current,
        std::cmp::Ordering::Greater => Status::Newer,
    };
    Ok(Fetched {
        status,
        cache: Some(cache),
        reused,
        cooldown_ms,
    })
}

fn blocked(reply: &Reply) -> Result<Fetched, Error> {
    let status = if reply.cooldown_ms.is_some() || reply.status == StatusCode::TOO_MANY_REQUESTS {
        Status::Throttled
    } else if matches!(
        reply.status,
        StatusCode::NOT_FOUND | StatusCode::FORBIDDEN | StatusCode::UNAUTHORIZED
    ) {
        Status::Unavailable
    } else if reply.status.is_server_error() {
        return Err(Error::Network);
    } else {
        return Err(Error::InvalidResponse);
    };
    Ok(Fetched {
        status,
        cache: None,
        reused: false,
        cooldown_ms: reply.cooldown_ms,
    })
}
