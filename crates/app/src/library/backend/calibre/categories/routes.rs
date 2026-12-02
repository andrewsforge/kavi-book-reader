//! Exact source/prefix/library checks for numeric and format category routes.

use super::Kind;
use crate::library::backend::calibre::{error::Error, source::Source};
use reqwest::Url;

fn endpoint(source: &Source, segments: &[&str]) -> Result<Url, Error> {
    let mut url = Url::parse(source.base()).map_err(|_| Error::Address)?;
    url.path_segments_mut()
        .map_err(|()| Error::Address)?
        .pop_if_empty()
        .extend(segments.iter().copied());
    Ok(url)
}

fn hex(value: &str) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(value.len() * 2);
    for byte in value.bytes() {
        out.push(char::from(DIGITS[usize::from(byte >> 4)]));
        out.push(char::from(DIGITS[usize::from(byte & 15)]));
    }
    out
}

/// Build one validated category endpoint without trusting transport URLs from disk.
///
/// # Errors
/// Rejects foreign keys, control characters and excessive category depth/length.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn category(source: &Source, kind: Kind, path: &str) -> Result<Url, Error> {
    if path.len() > 8192
        || path.chars().any(char::is_control)
        || (path != kind.key() && !path.starts_with(&format!("{}.", kind.key())))
        || path.split('.').count() > 64
        || path.split('.').any(str::is_empty)
    {
        return Err(Error::Compatibility);
    }
    endpoint(source, &["ajax", "category", &hex(path), source.library()])
}

fn exact_url(source: &Source, value: &str) -> Result<Url, Error> {
    if value.len() > 20_000 {
        return Err(Error::Compatibility);
    }
    let base = Url::parse(source.base()).map_err(|_| Error::Address)?;
    let url = base.join(value).map_err(|_| Error::Compatibility)?;
    if url.origin() != base.origin()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(Error::Redirect);
    }
    Ok(url)
}

/// Decode an API category link only when it re-encodes to this exact source route.
///
/// # Errors
/// Rejects malformed hex, another category/source/prefix/library and excessive input.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn decode_category(source: &Source, kind: Kind, value: &str) -> Result<String, Error> {
    let url = exact_url(source, value)?;
    let stem = endpoint(source, &["ajax", "category"])?;
    let route = url
        .path()
        .strip_prefix(&format!("{}/", stem.path()))
        .ok_or(Error::Redirect)?;
    let encoded = route.split('/').next().ok_or(Error::Compatibility)?;
    let path = decode_hex(encoded)?;
    if category(source, kind, &path)? != url {
        return Err(Error::Redirect);
    }
    Ok(path)
}

fn decode_hex(value: &str) -> Result<String, Error> {
    if value.is_empty()
        || value.len() > 16_384
        || !value.len().is_multiple_of(2)
        || !value.bytes().all(|byte| byte.is_ascii_hexdigit())
    {
        return Err(Error::Compatibility);
    }
    let mut bytes = Vec::with_capacity(value.len() / 2);
    for index in (0..value.len()).step_by(2) {
        bytes.push(
            u8::from_str_radix(&value[index..index + 2], 16).map_err(|_| Error::Compatibility)?,
        );
    }
    String::from_utf8(bytes).map_err(|_| Error::Compatibility)
}

/// Validate one exact value membership; numeric IDs and format names remain distinct.
///
/// # Errors
/// Rejects malformed values, another category/source/library, queries and fragments.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn membership(source: &Source, kind: Kind, value: &str) -> Result<Url, Error> {
    membership_value(source, kind, value).map(|(url, _)| url)
}

pub(super) fn membership_value(
    source: &Source,
    kind: Kind,
    value: &str,
) -> Result<(Url, String), Error> {
    let url = exact_url(source, value)?;
    let stem = endpoint(source, &["ajax", "books_in", &hex(kind.key())])?;
    let rest = url
        .path()
        .strip_prefix(&format!("{}/", stem.path()))
        .ok_or(Error::Redirect)?;
    let encoded = rest.split('/').next().ok_or(Error::Compatibility)?;
    let id = decode_hex(encoded)?;
    let valid = if kind == Kind::Formats {
        super::super::identity::valid_format(&id)
    } else {
        id.parse::<u64>().ok().is_some_and(|id| id > 0) && id.bytes().all(|b| b.is_ascii_digit())
    };
    if !valid
        || endpoint(
            source,
            &[
                "ajax",
                "books_in",
                &hex(kind.key()),
                encoded,
                source.library(),
            ],
        )? != url
    {
        return Err(Error::Compatibility);
    }
    Ok((url, id))
}
