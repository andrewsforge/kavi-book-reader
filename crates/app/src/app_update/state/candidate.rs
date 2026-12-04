//! Immutable release/asset identity shared by check metadata and native snapshots.

use super::super::error::Error;

/// One bounded universal APK identity; URLs are derived, never persisted redirects.
#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::app_update) struct Candidate {
    /// GitHub's immutable release record identity.
    pub release_id: u64,
    /// GitHub's selected uploaded APK asset identity.
    pub asset_id: u64,
    /// Exact stable semantic release tag.
    pub tag: String,
    /// Android code derived from that tag by the existing publication contract.
    pub version_code: u64,
    /// Expected APK byte length, not an in-memory APK payload.
    pub size: u64,
    /// Expected lowercase SHA-256 digest of the APK bytes.
    pub sha256: String,
}

impl Candidate {
    /// Validate the fixed release contract without reading a remote endpoint.
    ///
    /// # Errors
    /// Rejects invalid IDs, inconsistent version metadata, sizes or digests.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(in crate::app_update) fn validate(&self) -> Result<(), Error> {
        if self.release_id == 0
            || self.release_id > 0x7fff_ffff_ffff_ffff
            || self.asset_id == 0
            || self.asset_id > 0x7fff_ffff_ffff_ffff
            || version_code(&self.tag)? != self.version_code
            || self.size == 0
            || self.size > 512 * 1024 * 1024
            || self.sha256.len() != 64
            || !self
                .sha256
                .bytes()
                .all(|value| value.is_ascii_digit() || (b'a'..=b'f').contains(&value))
        {
            return Err(Error::InvalidState);
        }
        Ok(())
    }
}

/// Decode the existing tag-to-Android-code mapping, rejecting ambiguous components.
///
/// # Errors
/// Rejects non-stable tags, leading zeroes, overflow and minor/patch values >=100.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(in crate::app_update) fn version_code(tag: &str) -> Result<u64, Error> {
    if tag.len() > 64 {
        return Err(Error::InvalidState);
    }
    let mut parts = tag.strip_prefix('v').ok_or(Error::InvalidState)?.split('.');
    let mut component = || -> Result<u64, Error> {
        let value = parts.next().ok_or(Error::InvalidState)?;
        if value.is_empty()
            || (value.len() > 1 && value.starts_with('0'))
            || !value.bytes().all(|value| value.is_ascii_digit())
        {
            return Err(Error::InvalidState);
        }
        value.parse().map_err(|_| Error::InvalidState)
    };
    let major = component()?;
    let minor = component()?;
    let patch = component()?;
    if parts.next().is_some() || minor >= 100 || patch >= 100 {
        return Err(Error::InvalidState);
    }
    let code = major
        .checked_mul(10_000)
        .and_then(|value| value.checked_add(minor * 100))
        .and_then(|value| value.checked_add(patch))
        .ok_or(Error::InvalidState)?;
    if code > 0x7fff_ffff {
        return Err(Error::InvalidState);
    }
    Ok(code)
}
