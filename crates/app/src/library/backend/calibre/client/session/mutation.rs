//! A single destructive POST; only explicit pre-mutation authentication rejection can retry.

#![allow(
    clippy::future_not_send,
    reason = "Mutation lifetime stays with its App owner and live UI authority predicate"
)]

use super::{transport_error, Authentication, Session};
use crate::library::backend::calibre::{deletion::Failure, error::Error};
use reqwest::{header, redirect::Policy, Method, StatusCode, Url};
use std::time::Duration;

const DEADLINE: Duration = Duration::from_secs(12);
const MAX_BYTES: usize = 4096;

impl Session {
    /// Send only the explicit single-book endpoint. Never interpret an absent book as success.
    /// The caller retains durable intent through cancellation and consumes its prepared command.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(in crate::library::backend::calibre) async fn delete_book(
        &mut self,
        library: &str,
        id: u64,
        current: impl Fn() -> bool,
    ) -> Result<(), Failure> {
        if id == 0 || library.is_empty() {
            return Err(Failure::NotSent(Error::Address));
        }
        if !current() {
            return Err(Failure::NotSent(Error::SourceChanged));
        }
        let target = self
            .endpoint(&["cdb", "delete-books", &id.to_string(), library])
            .map_err(Failure::NotSent)?;
        // GET callers retain their pool/policy. The one mutation uses no transparent retry.
        let client = reqwest::Client::builder()
            .redirect(Policy::none())
            .retry(reqwest::retry::never())
            .connect_timeout(Duration::from_secs(4))
            .timeout(DEADLINE)
            .build()
            .map_err(|_| Failure::NotSent(Error::Connection))?;
        let mut may_have_executed = false;
        #[cfg(feature = "perf_metrics")]
        let started = std::time::Instant::now();
        let result = tokio::time::timeout(
            DEADLINE,
            self.delete_attempts(&client, &target, &current, &mut may_have_executed),
        )
        .await
        .unwrap_or({
            Err(if may_have_executed {
                Failure::Unknown(Error::Timeout)
            } else {
                Failure::NotSent(Error::Timeout)
            })
        });
        #[cfg(feature = "perf_metrics")]
        crate::perf_metrics::record(crate::perf_metrics::Event::LibraryDeletion {
            phase: "calibre_source",
            outcome: match &result {
                Ok(()) => "confirmed",
                Err(Failure::NotSent(_)) => "not_sent",
                Err(Failure::Refused(_)) => "refused",
                Err(Failure::Unknown(_)) => "unknown",
            },
            duration_us: started.elapsed().as_micros(),
        });
        result
    }

    async fn delete_attempts(
        &mut self,
        client: &reqwest::Client,
        target: &Url,
        current: &impl Fn() -> bool,
        may_have_executed: &mut bool,
    ) -> Result<(), Failure> {
        let mut auth_rounds = 0;
        loop {
            if !current() {
                return Err(Failure::NotSent(Error::SourceChanged));
            }
            let mut request = client
                .post(target.clone())
                .header(header::ACCEPT, "application/json")
                .header(header::CONTENT_LENGTH, "0");
            if let (Some(auth), Some(creds)) = (&mut self.authentication, &self.credentials) {
                request = auth
                    .apply(request, target, creds, &Method::POST)
                    .map_err(Failure::NotSent)?;
            }
            let request = request
                .build()
                .map_err(|_| Failure::NotSent(Error::Address))?;
            // No await separates the live owner check from issuing this attempt.
            if !current() {
                return Err(Failure::NotSent(Error::SourceChanged));
            }
            *may_have_executed = true;
            let response = client
                .execute(request)
                .await
                .map_err(|error| Failure::Unknown(transport_error(&error)))?;
            match response.status() {
                StatusCode::UNAUTHORIZED => {
                    *may_have_executed = false;
                    if self.credentials.is_none() {
                        return Err(Failure::Refused(Error::AuthenticationRequired));
                    }
                    if auth_rounds >= 2 {
                        return Err(Failure::Refused(Error::Authentication));
                    }
                    self.authentication = Some(
                        Authentication::challenge(response.headers(), self.authentication.as_ref())
                            .map_err(Failure::Refused)?,
                    );
                    auth_rounds += 1;
                }
                StatusCode::FORBIDDEN => return Err(Failure::Refused(Error::Access)),
                StatusCode::NOT_FOUND => return Err(Failure::Unknown(Error::Missing)),
                StatusCode::METHOD_NOT_ALLOWED => {
                    return Err(Failure::Refused(Error::DeleteUnavailable));
                }
                StatusCode::OK | StatusCode::CREATED => {
                    return receipt(response).await.map_err(Failure::Unknown);
                }
                status if status.is_redirection() => return Err(Failure::Unknown(Error::Redirect)),
                status if status.is_server_error() => return Err(Failure::Unknown(Error::Server)),
                _ => return Err(Failure::Unknown(Error::Compatibility)),
            }
        }
    }
}

async fn receipt(mut response: reqwest::Response) -> Result<(), Error> {
    let mime = response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("");
    if !mime
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .eq_ignore_ascii_case("application/json")
    {
        return Err(Error::Compatibility);
    }
    if response
        .content_length()
        .is_some_and(|length| length > MAX_BYTES as u64)
    {
        return Err(Error::ResponseTooLarge);
    }
    let mut bytes = Vec::with_capacity(64);
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|error| transport_error(&error))?
    {
        if bytes.len().saturating_add(chunk.len()) > MAX_BYTES {
            return Err(Error::ResponseTooLarge);
        }
        bytes.extend_from_slice(&chunk);
    }
    // Accept exactly an empty JSON object with optional JSON whitespace. No response
    // fields, array aliases or extra documents can be mistaken for confirmation.
    let mut syntax = bytes
        .into_iter()
        .filter(|byte| !matches!(byte, b' ' | b'\t' | b'\r' | b'\n'));
    if syntax.next() == Some(b'{') && syntax.next() == Some(b'}') && syntax.next().is_none() {
        Ok(())
    } else {
        Err(Error::Compatibility)
    }
}
