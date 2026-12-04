//! Preserve every usable server restriction, including beside malformed rate headers.

use super::super::error::Error;
use reqwest::{header::HeaderMap, StatusCode};

/// Update observed cooldown before returning any neighbouring-header parsing failure.
///
/// An ambiguous 403 and every 429 receive a conservative minimum pause. Absolute
/// dates are interpreted against the server's Date when supplied, avoiding a long
/// or prematurely expired interval caused only by a skewed device wall clock.
///
/// # Errors
/// Rejects malformed headers and unrepresentable times without erasing valid limits.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(in crate::app_update) fn cooldown(
    headers: &HeaderMap,
    status: StatusCode,
    now_ms: u64,
    observed: &mut Option<u64>,
) -> Result<Option<u64>, Error> {
    let minimum = now_ms
        .checked_add(60_000)
        .filter(|value| *value <= 0x7fff_ffff_ffff_ffff)
        .ok_or(Error::InvalidResponse)?;
    let has_retry = headers.contains_key("retry-after");
    if matches!(
        status,
        StatusCode::FORBIDDEN | StatusCode::TOO_MANY_REQUESTS
    ) || has_retry
    {
        retain(observed, minimum);
    }
    // A malformed calibration header must not erase a valid absolute restriction.
    let (server_now, mut invalid) = match server_time(headers, now_ms) {
        Ok(value) => (value, false),
        Err(_) => (now_ms, true),
    };
    match retry_after(headers, now_ms, server_now) {
        Ok(Some(until)) => retain(observed, until.max(minimum)),
        Ok(None) => {}
        Err(_) => invalid = true,
    }
    match text(headers, "x-ratelimit-remaining").and_then(|value| value.map(integer).transpose()) {
        Ok(Some(0)) => {
            retain(observed, minimum);
            match reset(headers, now_ms, server_now) {
                Ok(Some(until)) => retain(observed, until.max(minimum)),
                Ok(None) => {}
                Err(_) => invalid = true,
            }
        }
        Ok(_) => {}
        Err(_) => {
            retain(observed, minimum);
            invalid = true;
        }
    }
    if invalid {
        Err(Error::InvalidResponse)
    } else {
        Ok(*observed)
    }
}

fn retain(observed: &mut Option<u64>, until: u64) {
    *observed = Some(observed.unwrap_or(0).max(until));
}

fn retry_after(headers: &HeaderMap, now_ms: u64, server_now: u64) -> Result<Option<u64>, Error> {
    let Some(value) = text(headers, "retry-after")? else {
        return Ok(None);
    };
    let delay = if value.bytes().all(|byte| byte.is_ascii_digit()) {
        seconds(value)?
    } else {
        date(value)?.saturating_sub(server_now)
    };
    until(now_ms, delay).map(Some)
}

fn reset(headers: &HeaderMap, now_ms: u64, server_now: u64) -> Result<Option<u64>, Error> {
    let Some(value) = text(headers, "x-ratelimit-reset")? else {
        return Ok(None);
    };
    until(now_ms, seconds(value)?.saturating_sub(server_now)).map(Some)
}

fn server_time(headers: &HeaderMap, now_ms: u64) -> Result<u64, Error> {
    text(headers, "date")?.map_or(Ok(now_ms), date)
}

fn date(value: &str) -> Result<u64, Error> {
    let value = chrono::DateTime::parse_from_rfc2822(value).map_err(|_| Error::InvalidResponse)?;
    u64::try_from(value.timestamp_millis()).map_err(|_| Error::InvalidResponse)
}

fn until(now_ms: u64, delay: u64) -> Result<u64, Error> {
    now_ms
        .checked_add(delay)
        .filter(|value| *value <= 0x7fff_ffff_ffff_ffff)
        .ok_or(Error::InvalidResponse)
}

fn text<'a>(headers: &'a HeaderMap, name: &str) -> Result<Option<&'a str>, Error> {
    let mut values = headers.get_all(name).iter();
    let first = values.next();
    if values.next().is_some() {
        return Err(Error::InvalidResponse);
    }
    first
        .map(|value| {
            let value = value.to_str().map_err(|_| Error::InvalidResponse)?;
            if value.is_empty() || value.len() > 64 || value.trim() != value {
                return Err(Error::InvalidResponse);
            }
            Ok(value)
        })
        .transpose()
}

fn integer(value: &str) -> Result<u64, Error> {
    if value.is_empty() || !value.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(Error::InvalidResponse);
    }
    value.parse().map_err(|_| Error::InvalidResponse)
}

fn seconds(value: &str) -> Result<u64, Error> {
    integer(value)?
        .checked_mul(1000)
        .filter(|value| *value <= 0x7fff_ffff_ffff_ffff)
        .ok_or(Error::InvalidResponse)
}
