//! Select one complete stable release from the fixed latest-release API.

mod asset;

use super::{
    checksum,
    error::Error,
    state::{
        cache::Cache,
        candidate::{version_code, Candidate},
    },
};
use asset::Asset;

/// Maximum complete metadata response before typed JSON decoding.
pub(super) const MAX_BYTES: usize = 524_288;

#[derive(serde::Deserialize)]
struct Response {
    id: u64,
    tag_name: String,
    draft: bool,
    prerelease: bool,
    #[serde(deserialize_with = "super::state::required_option")]
    published_at: Option<String>,
    #[serde(deserialize_with = "super::state::required_option")]
    body: Option<String>,
    assets: Vec<Asset>,
}

/// Validated published metadata waiting only for optional checksum-artifact bytes.
#[derive(Debug)]
pub(super) struct Release {
    id: u64,
    tag: String,
    version_code: u64,
    apk: Asset,
    notes: String,
    /// A selected checksum asset, if supplied by this published release.
    pub checksums: Option<Asset>,
}

impl Release {
    /// Select one uploaded universal APK, refusing drafts, ambiguity and stale versions.
    ///
    /// # Errors
    /// Rejects malformed/bounded metadata, missing publication or contradictory identities.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(super) fn decode(bytes: &[u8], installed: u64) -> Result<Self, Error> {
        if bytes.is_empty() || bytes.len() > MAX_BYTES {
            return Err(Error::InvalidRelease);
        }
        let value: Response = serde_json::from_slice(bytes).map_err(|_| Error::InvalidRelease)?;
        let code = version_code(&value.tag_name).map_err(|_| Error::InvalidRelease)?;
        if value.id == 0
            || value.id > 0x7fff_ffff_ffff_ffff
            || value.draft
            || value.prerelease
            || value.assets.len() > 32
        {
            return Err(Error::InvalidRelease);
        }
        let published = value.published_at.as_deref().ok_or(Error::InvalidRelease)?;
        if published.len() > 64 || chrono::DateTime::parse_from_rfc3339(published).is_err() {
            return Err(Error::InvalidRelease);
        }
        if code < installed {
            return Err(Error::StaleRelease);
        }
        let expected = format!("kavi-reader-{}-release.apk", value.tag_name);
        let mut apk = None;
        let mut checksums = None;
        for asset in value.assets {
            if asset.name.is_empty() || asset.name.len() > 255 {
                return Err(Error::InvalidRelease);
            }
            if asset.name.to_ascii_lowercase().ends_with(".apk") {
                if asset.name != expected || apk.replace(asset).is_some() {
                    return Err(Error::InvalidRelease);
                }
            } else if asset.name == "SHA256SUMS" && checksums.replace(asset).is_some() {
                return Err(Error::InvalidRelease);
            }
        }
        let apk = apk.ok_or(Error::InvalidRelease)?;
        apk.validate(&value.tag_name, 512 * 1024 * 1024)?;
        if let Some(checksums) = &checksums {
            checksums.validate(&value.tag_name, checksum::MAX_BYTES as u64)?;
            if checksums.id == apk.id {
                return Err(Error::InvalidRelease);
            }
        }
        if apk.digest.is_none() && checksums.is_none() {
            return Err(Error::InvalidRelease);
        }
        let mut notes = value.body.unwrap_or_default();
        notes.retain(|value| !value.is_control() || matches!(value, '\n' | '\r' | '\t'));
        // Leave room for JSON escaping and policy fields in the bounded durable record.
        let mut end = notes.len().min(8192);
        while !notes.is_char_boundary(end) {
            end -= 1;
        }
        notes.truncate(end);
        Ok(Self {
            id: value.id,
            tag: value.tag_name,
            version_code: code,
            apk,
            notes,
            checksums,
        })
    }

    /// Bind all available digest evidence and construct the only persistable cache value.
    ///
    /// # Errors
    /// Rejects absent required checksum bytes, mismatched sizes/digests or an invalid `ETag`.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(super) fn finish(self, bytes: Option<&[u8]>, etag: Option<String>) -> Result<Cache, Error> {
        let mut expected = self
            .apk
            .digest
            .as_deref()
            .map(checksum::asset_digest)
            .transpose()?;
        match (self.checksums, bytes) {
            (Some(asset), Some(bytes)) => {
                if bytes.len() as u64 != asset.size {
                    return Err(Error::InvalidRelease);
                }
                if let Some(digest) = &asset.digest {
                    use sha2::Digest;
                    let actual = format!("{:x}", sha2::Sha256::digest(bytes));
                    if actual != checksum::asset_digest(digest)? {
                        return Err(Error::InvalidRelease);
                    }
                }
                let from_file = checksum::matching(bytes, &self.apk.name)?;
                if expected.as_ref().is_some_and(|digest| *digest != from_file) {
                    return Err(Error::InvalidRelease);
                }
                expected = Some(from_file);
            }
            (None, None) => {}
            _ => return Err(Error::InvalidRelease),
        }
        let cache = Cache {
            verification: 1,
            candidate: Candidate {
                release_id: self.id,
                asset_id: self.apk.id,
                tag: self.tag,
                version_code: self.version_code,
                size: self.apk.size,
                sha256: expected.ok_or(Error::InvalidRelease)?,
            },
            notes: self.notes,
            etag,
        };
        cache.validate().map_err(|_| Error::InvalidRelease)?;
        Ok(cache)
    }
}
