//! Anonymous, bounded transport for one fixed release source and checksum assets.

mod body;
mod rate;

use super::{checksum, error::Error, release};
use reqwest::{header, redirect::Policy, StatusCode, Url};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const LATEST: &str = "https://api.github.com/repos/andrewsforge/kavi-book-reader/releases/latest";
const ASSETS: &str = "/repos/andrewsforge/kavi-book-reader/releases/assets/";
/// One command's admission budget, including any time spent in the bounded mailbox.
pub(super) const CHECK_TIMEOUT: Duration = Duration::from_secs(30);

/// One response with bounded metadata and no retained signed redirect location.
pub(super) struct Reply {
    /// Real HTTP status, never converted into an up-to-date claim by transport.
    pub status: StatusCode,
    /// Successfully consumed metadata/checksum bytes, empty for non-200 replies.
    pub bytes: Vec<u8>,
    /// The representation validator, persisted only after complete domain validation.
    pub etag: Option<String>,
    /// Absolute server limit; the scheduler may not bypass it for a manual action.
    pub cooldown_ms: Option<u64>,
}

/// One check's independent client, fixed total deadline and actual request/byte counts.
pub(super) struct Client {
    transport: reqwest::Client,
    /// Monotonic deadline shared by admission, transport and result delivery.
    pub deadline: Instant,
    /// Number of actual application-level GET attempts, including redirects.
    pub requests: u8,
    /// Completed bounded body bytes; excludes interrupted/rejected bodies and wire overhead.
    #[cfg(feature = "perf_metrics")]
    pub body_bytes: u64,
    /// Greatest server cooldown observed, retained even if later payload validation fails.
    pub cooldown_ms: Option<u64>,
}

impl Client {
    /// Construct an anonymous client without cookies, proxies or shared library credentials.
    ///
    /// # Errors
    /// Returns a bounded failure if the HTTP stack cannot be configured.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(super) fn new(deadline: Instant) -> Result<Self, Error> {
        let deadline = deadline.min(Instant::now() + CHECK_TIMEOUT);
        if Instant::now() >= deadline {
            return Err(Error::Timeout);
        }
        let transport = reqwest::Client::builder()
            .https_only(true)
            .no_proxy()
            .no_gzip()
            .no_brotli()
            .no_deflate()
            .no_zstd()
            .redirect(Policy::none())
            .retry(reqwest::retry::never())
            .connect_timeout(Duration::from_secs(8))
            .timeout(Duration::from_secs(20))
            .user_agent("KaviReader-Updater/1")
            .build()
            .map_err(|_| Error::Network)?;
        Ok(Self {
            transport,
            deadline,
            requests: 0,
            #[cfg(feature = "perf_metrics")]
            body_bytes: 0,
            cooldown_ms: None,
        })
    }

    /// Fetch only the fixed latest-release endpoint; API redirects are not followed.
    ///
    /// # Errors
    /// Returns bounded transport, deadline, redirect or response-validation failures.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(super) async fn latest(&mut self, etag: Option<&str>) -> Result<Reply, Error> {
        self.fetch(LATEST, etag, release::MAX_BYTES, false).await
    }

    /// Fetch SHA256SUMS by its immutable selected asset ID, never by a mutable tag URL.
    ///
    /// # Errors
    /// Rejects non-source URLs, untrusted destinations, oversized bodies and transport errors.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(super) async fn checksums(&mut self, asset_id: u64) -> Result<Reply, Error> {
        if asset_id == 0 || asset_id > 0x7fff_ffff_ffff_ffff {
            return Err(Error::InvalidRelease);
        }
        let url = format!("https://api.github.com{ASSETS}{asset_id}");
        self.fetch(&url, None, checksum::MAX_BYTES, true).await
    }

    /// Reject a parsed result that arrived after this operation's admission deadline.
    ///
    /// # Errors
    /// Returns Timeout once the complete discovery deadline has expired.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(super) fn ensure_current(&self) -> Result<(), Error> {
        if Instant::now() >= self.deadline {
            Err(Error::Timeout)
        } else {
            Ok(())
        }
    }

    async fn fetch(
        &mut self,
        url: &str,
        etag: Option<&str>,
        maximum: usize,
        artifact: bool,
    ) -> Result<Reply, Error> {
        self.ensure_current()?;
        let deadline = self.deadline;
        let result = tokio::time::timeout_at(
            tokio::time::Instant::from_std(deadline),
            self.receive(url, etag, maximum, artifact),
        )
        .await
        .map_err(|_| Error::Timeout)?;
        if Instant::now() >= deadline {
            Err(Error::Timeout)
        } else {
            result
        }
    }

    async fn receive(
        &mut self,
        source: &str,
        etag: Option<&str>,
        maximum: usize,
        artifact: bool,
    ) -> Result<Reply, Error> {
        let original = Url::parse(source).map_err(|_| Error::RedirectRejected)?;
        let mut url = original.clone();
        for redirects in 0..=3 {
            self.ensure_current()?;
            if self.requests >= 6 {
                return Err(Error::InvalidResponse);
            }
            let mut request = self
                .transport
                .get(url.clone())
                .header(header::ACCEPT_ENCODING, "identity");
            if url.host_str() == Some("api.github.com") {
                request = request.header("X-GitHub-Api-Version", "2026-03-10");
            }
            request = request.header(
                header::ACCEPT,
                if artifact {
                    "application/octet-stream"
                } else {
                    "application/vnd.github+json"
                },
            );
            if !artifact {
                if let Some(etag) = etag {
                    request = request.header(header::IF_NONE_MATCH, etag);
                }
            }
            self.ensure_current()?;
            self.requests += 1;
            let mut response = request
                .send()
                .await
                .map_err(|error| transport_error(&error))?;
            let status = response.status();
            let now = wall_time_ms()?;
            let cooldown_ms =
                rate::cooldown(response.headers(), status, now, &mut self.cooldown_ms)?;
            if matches!(status.as_u16(), 301 | 302 | 303 | 307 | 308) {
                if cooldown_ms.is_some() {
                    return Ok(Reply {
                        status,
                        bytes: Vec::new(),
                        etag: None,
                        cooldown_ms,
                    });
                }
                if !artifact || redirects == 3 {
                    return Err(Error::RedirectRejected);
                }
                let location = response
                    .headers()
                    .get(header::LOCATION)
                    .and_then(|value| value.to_str().ok())
                    .filter(|value| value.len() <= 8192)
                    .ok_or(Error::RedirectRejected)?;
                let next = url.join(location).map_err(|_| Error::RedirectRejected)?;
                if !artifact_destination(&next, &original) {
                    return Err(Error::RedirectRejected);
                }
                url = next;
                continue;
            }
            let mut validators = response.headers().get_all(header::ETAG).iter();
            let validator = validators.next();
            if validators.next().is_some() {
                return Err(Error::InvalidResponse);
            }
            let etag = validator
                .map(|value| {
                    value
                        .to_str()
                        .ok()
                        .filter(|value| !value.is_empty() && value.len() <= 1024)
                        .map(str::to_owned)
                        .ok_or(Error::InvalidResponse)
                })
                .transpose()?;
            let bytes = if status == StatusCode::OK {
                let bytes = body::read(&mut response, maximum, artifact).await?;
                #[cfg(feature = "perf_metrics")]
                {
                    self.body_bytes = self.body_bytes.saturating_add(bytes.len() as u64);
                }
                bytes
            } else {
                Vec::new()
            };
            return Ok(Reply {
                status,
                bytes,
                etag,
                cooldown_ms,
            });
        }
        Err(Error::RedirectRejected)
    }
}

fn transport_error(error: &reqwest::Error) -> Error {
    if error.is_timeout() {
        Error::Timeout
    } else {
        Error::Network
    }
}

fn secure(url: &Url) -> bool {
    url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && url.port_or_known_default() == Some(443)
        && url.fragment().is_none()
}

fn asset_origin(url: &Url) -> bool {
    if !secure(url) || url.host_str() != Some("api.github.com") || url.query().is_some() {
        return false;
    }
    let Some(id) = url.path().strip_prefix(ASSETS) else {
        return false;
    };
    !id.is_empty()
        && id.bytes().all(|byte| byte.is_ascii_digit())
        && id
            .parse::<u64>()
            .is_ok_and(|value| value > 0 && value <= 0x7fff_ffff_ffff_ffff)
}

fn artifact_destination(url: &Url, original: &Url) -> bool {
    if !secure(url) {
        return false;
    }
    if asset_origin(url) {
        return url.path() == original.path();
    }
    matches!(
        url.host_str(),
        Some("release-assets.githubusercontent.com" | "objects.githubusercontent.com")
    ) && (url.path().starts_with("/github-production-release-asset/")
        || url
            .path()
            .starts_with("/github-production-release-asset-2e65be/"))
}

/// Capture current representable wall time for HTTP limits and check receipts.
///
/// # Errors
/// Rejects a pre-epoch clock or a value outside the persisted timestamp domain.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) fn wall_time_ms() -> Result<u64, Error> {
    let value = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| Error::InvalidState)?
        .as_millis();
    u64::try_from(value)
        .ok()
        .filter(|value| *value <= 0x7fff_ffff_ffff_ffff)
        .ok_or(Error::InvalidState)
}
