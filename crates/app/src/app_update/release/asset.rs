//! Uploaded asset identity from the fixed GitHub Releases response.

use super::super::{checksum, error::Error};

/// Selected metadata only; remote URLs are validated and never persisted as redirects.
#[derive(Debug, serde::Deserialize)]
pub(in crate::app_update) struct Asset {
    /// Immutable GitHub asset identity.
    pub id: u64,
    /// Exact uploaded basename.
    pub name: String,
    /// GitHub's upload state, which must be uploaded for a selected asset.
    pub state: String,
    /// Expected byte size of this uploaded object.
    pub size: u64,
    /// Optional checksum in the selected REST representation.
    #[serde(deserialize_with = "crate::app_update::state::required_option")]
    pub digest: Option<String>,
    /// Must equal the derived release URL; never an arbitrary caller download URL.
    pub browser_download_url: String,
}

impl Asset {
    /// Validate one selected uploaded object against its exact tag and size boundary.
    ///
    /// # Errors
    /// Rejects inconsistent identity, upload state, URL, size or digest metadata.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(in crate::app_update) fn validate(&self, tag: &str, maximum: u64) -> Result<(), Error> {
        if self.id == 0
            || self.id > 0x7fff_ffff_ffff_ffff
            || self.state != "uploaded"
            || self.size == 0
            || self.size > maximum
            || self.browser_download_url
                != format!(
                    "https://github.com/andrewsforge/kavi-book-reader/releases/download/{tag}/{}",
                    self.name
                )
        {
            return Err(Error::InvalidRelease);
        }
        if let Some(digest) = &self.digest {
            checksum::asset_digest(digest)?;
        }
        Ok(())
    }
}
