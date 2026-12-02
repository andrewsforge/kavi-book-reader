//! Canonical locators: `calibre://source/<base64url-base>/<base64url-library>`.
//!
//! URL-safe unpadded encoding keeps segment boundaries independent of server
//! prefixes and library names. Locators contain no account or credentials.
//! Request owners capture the source and account revision; editing either
//! cancels the previous probe and invalidates its result before saving.

use super::error::Error;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use reqwest::Url;

/// Validated server base/prefix and selected Calibre library, not a transport URL.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    base: Url,
    library: String,
}

/// Validate and normalize a user-supplied base URL, preserving its URL prefix.
///
/// # Errors
/// Rejects non-HTTP schemes, credentials, queries, fragments and oversized input.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn base_url(value: &str) -> Result<Url, Error> {
    if value.len() > 2048 {
        return Err(Error::Address);
    }
    let mut url = Url::parse(value.trim()).map_err(|_| Error::Address)?;
    if !matches!(url.scheme(), "http" | "https")
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(Error::Address);
    }
    let path = format!("{}/", url.path().trim_end_matches('/'));
    url.set_path(&path);
    Ok(url)
}

/// Parse a server address into HTTPS-first and HTTP-fallback probe candidates.
/// Explicit ports and path prefixes survive either supplied scheme unchanged.
///
/// # Errors
/// Rejects invalid addresses, unsupported schemes and credential-bearing input.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn probe_urls(value: &str) -> Result<[Url; 2], Error> {
    let value = value.trim();
    if value.is_empty() || value.len() > 2048 {
        return Err(Error::Address);
    }
    let address = match value.split_once("://") {
        Some((scheme, address))
            if scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http") =>
        {
            address
        }
        Some(_) => return Err(Error::Address),
        None => value,
    };
    Ok([
        base_url(&format!("https://{address}"))?,
        base_url(&format!("http://{address}"))?,
    ])
}

impl Source {
    /// Construct a source after discovery has confirmed the chosen library ID.
    ///
    /// # Errors
    /// Rejects an invalid base or empty/oversized library ID.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn new(base: &str, library: &str) -> Result<Self, Error> {
        if library.trim().is_empty() || library.len() > 256 || library.chars().any(char::is_control)
        {
            return Err(Error::Address);
        }
        Ok(Self {
            base: base_url(base)?,
            library: library.to_owned(),
        })
    }

    /// Decode a canonical secret-free locator; URLs returned by the server are not locators.
    ///
    /// # Errors
    /// Rejects malformed, noncanonical or credential-bearing locators.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn parse(locator: &str) -> Result<Self, Error> {
        if locator.len() > 4096 {
            return Err(Error::Address);
        }
        let rest = locator
            .strip_prefix("calibre://source/")
            .ok_or(Error::Address)?;
        let (base, library) = rest.split_once('/').ok_or(Error::Address)?;
        let decode = |part: &str| -> Result<String, Error> {
            let bytes = URL_SAFE_NO_PAD.decode(part).map_err(|_| Error::Address)?;
            String::from_utf8(bytes).map_err(|_| Error::Address)
        };
        let source = Self::new(&decode(base)?, &decode(library)?)?;
        if source.locator() != locator {
            return Err(Error::Address);
        }
        Ok(source)
    }

    /// Stable source root used by `LibraryDef` and the URI registry.
    #[must_use]
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn locator(&self) -> String {
        format!(
            "calibre://source/{}/{}",
            URL_SAFE_NO_PAD.encode(self.base.as_str()),
            URL_SAFE_NO_PAD.encode(&self.library)
        )
    }

    /// Verified transport base, including its normalized trailing prefix separator.
    #[must_use]
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn base(&self) -> &str {
        self.base.as_str()
    }

    /// Complete configured hostname for source cards, without scheme or path.
    #[must_use]
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn host(&self) -> &str {
        self.base.host_str().unwrap_or_default()
    }

    /// Library-local identifier obtained from library-info, not a filesystem path.
    #[must_use]
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn library(&self) -> &str {
        &self.library
    }
}
