//! Source-owned Calibre transport; reads and destructive writes have distinct outcomes.

mod mutation;

use super::super::{auth::Authentication, error::Error, source::base_url};
use crate::library::creds::calibre::Credentials;
use reqwest::{header, redirect::Policy, StatusCode, Url};
use serde::de::DeserializeOwned;
use std::{sync::Arc, time::Duration};
use tokio::sync::Semaphore;

static JSON_WORK: Semaphore = Semaphore::const_new(2);

/// Source-owned HTTP connection pool and account; forks share only immutable inputs.
pub struct Session {
    base: Url,
    client: reqwest::Client,
    credentials: Option<Arc<Credentials>>,
    authentication: Option<Authentication>,
}

impl Session {
    /// Create a bounded client for an explicitly configured HTTP(S) source.
    ///
    /// # Errors
    /// Rejects invalid source/account input and client setup failure.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn new(base: &str, credentials: Option<Arc<Credentials>>) -> Result<Self, Error> {
        let base = base_url(base)?;
        if let Some(creds) = &credentials {
            creds.validate()?;
        }
        let client = reqwest::Client::builder()
            .redirect(Policy::none())
            .connect_timeout(Duration::from_secs(4))
            .timeout(Duration::from_secs(8))
            .build()
            .map_err(|_| Error::Connection)?;
        Ok(Self {
            base,
            client,
            credentials,
            authentication: None,
        })
    }

    /// Share the pool/account for a bounded parallel request, with independent nonce state.
    #[must_use]
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn fork(&self) -> Self {
        Self {
            base: self.base.clone(),
            client: self.client.clone(),
            credentials: self.credentials.clone(),
            authentication: None,
        }
    }

    /// Resolve a returned link without changing origin or forwarding credentials elsewhere.
    ///
    /// # Errors
    /// Rejects oversized, off-origin, userinfo-bearing or fragment-bearing links.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn resolve(&self, link: &str) -> Result<Url, Error> {
        if link.len() > 4096 {
            return Err(Error::Address);
        }
        let url = self.base.join(link).map_err(|_| Error::Address)?;
        if url.origin() != self.base.origin()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.fragment().is_some()
        {
            return Err(Error::Redirect);
        }
        Ok(url)
    }

    /// Build a library-specific endpoint with encoded path segments, preserving URL prefixes.
    ///
    /// # Errors
    /// Reports an invalid transport base.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn endpoint(&self, segments: &[&str]) -> Result<Url, Error> {
        let mut url = self.base.clone();
        url.path_segments_mut()
            .map_err(|()| Error::Address)?
            .pop_if_empty()
            .extend(segments.iter().copied());
        Ok(url)
    }

    /// Decode bounded JSON metadata off the UI executor; dropping the future cancels I/O.
    ///
    /// # Errors
    /// Reports transport/authentication, response bounds and typed decoding failures.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub async fn json<T: DeserializeOwned + Send + 'static>(
        &mut self,
        url: Url,
        limit: usize,
    ) -> Result<T, Error> {
        #[cfg(feature = "perf_metrics")]
        crate::perf_metrics::record(crate::perf_metrics::Event::LibraryCatalog {
            operation: "calibre_metadata_request",
            rows: 1,
        });
        let (bytes, mime) = self.bytes(url, limit).await?;
        if mime != "application/json" {
            return Err(Error::Compatibility);
        }
        let permit = JSON_WORK
            .acquire()
            .await
            .map_err(|_| Error::Compatibility)?;
        tokio::task::spawn_blocking(move || {
            // The parser, not its cancelable UI waiter, owns the bounded CPU slot.
            let _permit = permit;
            serde_json::from_slice(&bytes).map_err(|_| Error::Compatibility)
        })
        .await
        .map_err(|_| Error::Compatibility)?
    }

    /// Fetch bounded bytes and normalized MIME through the same authenticated source.
    ///
    /// # Errors
    /// Reports authentication, redirects, timeouts, access and oversized response failures.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub async fn bytes(&mut self, url: Url, limit: usize) -> Result<(Vec<u8>, String), Error> {
        self.transfer(url, limit, Duration::from_secs(12), None)
            .await
    }

    /// Stream one selected format with bounded bytes, an absolute deadline and coalesced progress.
    ///
    /// # Errors
    /// Returns sanitized authentication, transport, response-bound or deadline failures.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub async fn transfer(
        &mut self,
        url: Url,
        limit: usize,
        deadline: Duration,
        progress: Option<&tokio::sync::watch::Sender<(u64, Option<u64>)>>,
    ) -> Result<(Vec<u8>, String), Error> {
        let mut target = self.resolve(url.as_str())?;
        let route = (target.path().to_owned(), target.query().map(str::to_owned));
        let operation = async {
            let mut auth_rounds = 0;
            let mut redirects = 0;
            loop {
                let mut request = self.client.get(target.clone()).timeout(deadline);
                if let (Some(auth), Some(creds)) = (&mut self.authentication, &self.credentials) {
                    request = auth.apply(request, &target, creds, &reqwest::Method::GET)?;
                }
                let mut response = request
                    .send()
                    .await
                    .map_err(|error| transport_error(&error))?;
                match response.status() {
                    StatusCode::UNAUTHORIZED => {
                        if self.credentials.is_none() {
                            return Err(Error::AuthenticationRequired);
                        }
                        if auth_rounds >= 2 {
                            return Err(Error::Authentication);
                        }
                        self.authentication = Some(Authentication::challenge(
                            response.headers(),
                            self.authentication.as_ref(),
                        )?);
                        auth_rounds += 1;
                    }
                    StatusCode::FORBIDDEN => return Err(Error::Access),
                    StatusCode::NOT_FOUND => return Err(Error::Missing),
                    status if status.is_server_error() => return Err(Error::Server),
                    status if status.is_redirection() => {
                        if redirects >= 3 {
                            return Err(Error::Redirect);
                        }
                        let location = response
                            .headers()
                            .get(header::LOCATION)
                            .and_then(|v| v.to_str().ok())
                            .ok_or(Error::Redirect)?;
                        let redirected = self.resolve(
                            target.join(location).map_err(|_| Error::Redirect)?.as_str(),
                        )?;
                        // Origin alone does not protect a preview from becoming a book download,
                        // or a bounded metadata query from becoming an eager whole-catalogue query.
                        if redirected.path() != route.0 || redirected.query() != route.1.as_deref()
                        {
                            return Err(Error::Redirect);
                        }
                        target = redirected;
                        redirects += 1;
                    }
                    StatusCode::OK => {
                        if response
                            .content_length()
                            .is_some_and(|length| length > limit as u64)
                        {
                            return Err(Error::ResponseTooLarge);
                        }
                        let mime = response
                            .headers()
                            .get(header::CONTENT_TYPE)
                            .and_then(|v| v.to_str().ok())
                            .unwrap_or("")
                            .split(';')
                            .next()
                            .unwrap_or("")
                            .trim()
                            .to_ascii_lowercase();
                        let mut bytes = Vec::with_capacity(4096.min(limit));
                        let total = response.content_length();
                        if let Some(progress) = progress {
                            progress.send_replace((0, total));
                        }
                        while let Some(chunk) = response
                            .chunk()
                            .await
                            .map_err(|error| transport_error(&error))?
                        {
                            if bytes.len().saturating_add(chunk.len()) > limit {
                                return Err(Error::ResponseTooLarge);
                            }
                            bytes.extend_from_slice(&chunk);
                            if let Some(progress) = progress {
                                progress.send_replace((bytes.len() as u64, total));
                            }
                        }
                        return Ok((bytes, mime));
                    }
                    _ => return Err(Error::Compatibility),
                }
            }
        };
        tokio::time::timeout(deadline, operation)
            .await
            .map_err(|_| Error::Timeout)?
    }
}

fn transport_error(error: &reqwest::Error) -> Error {
    if error.is_timeout() {
        Error::Timeout
    } else {
        Error::Connection
    }
}
