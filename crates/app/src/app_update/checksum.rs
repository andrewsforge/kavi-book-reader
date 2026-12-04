//! Strict SHA-256 evidence for one exact uploaded release asset.

use super::error::Error;

/// Maximum bytes accepted for the existing SHA256SUMS publication artifact.
pub(super) const MAX_BYTES: usize = 16_384;

/// Decode a GitHub asset digest without accepting another algorithm or partial hash.
///
/// # Errors
/// Rejects an unknown algorithm or anything other than 64 hexadecimal digits.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) fn asset_digest(value: &str) -> Result<String, Error> {
    hex(value.strip_prefix("sha256:").ok_or(Error::InvalidRelease)?)
}

/// Read exactly one matching basename from a bounded GNU-style SHA256SUMS file.
///
/// Other entries must also be plain safe basenames. Duplicate matching entries,
/// escaped filenames, paths, malformed hashes and extra interpretation are refused.
///
/// # Errors
/// Rejects malformed, oversized or ambiguous checksum evidence.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) fn matching(bytes: &[u8], expected: &str) -> Result<String, Error> {
    if bytes.is_empty() || bytes.len() > MAX_BYTES {
        return Err(Error::InvalidRelease);
    }
    let content = std::str::from_utf8(bytes).map_err(|_| Error::InvalidRelease)?;
    let mut matched = None;
    let mut count = 0;
    for line in content.lines() {
        count += 1;
        if count > 128 {
            return Err(Error::InvalidRelease);
        }
        let digest = line.get(..64).ok_or(Error::InvalidRelease)?;
        let marker = line.get(64..66).ok_or(Error::InvalidRelease)?;
        let name = line.get(66..).ok_or(Error::InvalidRelease)?;
        if !matches!(marker, "  " | " *")
            || name.is_empty()
            || name.len() > 255
            || name.trim() != name
            || name == "."
            || name == ".."
            || name
                .chars()
                .any(|value| value.is_control() || matches!(value, '/' | '\\'))
        {
            return Err(Error::InvalidRelease);
        }
        let digest = hex(digest)?;
        if name == expected && matched.replace(digest).is_some() {
            return Err(Error::InvalidRelease);
        }
    }
    matched.ok_or(Error::InvalidRelease)
}

fn hex(value: &str) -> Result<String, Error> {
    if value.len() != 64 || !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(Error::InvalidRelease);
    }
    Ok(value.to_ascii_lowercase())
}
