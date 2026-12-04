//! Validated release metadata paired with the conditional request validator.

use super::{super::error::Error, candidate::Candidate};

/// The exact accepted metadata associated with an optional `ETag`.
#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::app_update) struct Cache {
    /// Checksum-binding policy; absent legacy values require a fresh representation.
    #[serde(default)]
    pub verification: u8,
    /// The selected release/asset identity, not a mutable latest-download URL.
    pub candidate: Candidate,
    /// Bounded public release notes; rendering still treats these as untrusted text.
    pub notes: String,
    /// Conditional request validator for exactly this validated representation.
    #[serde(deserialize_with = "super::required_option")]
    pub etag: Option<String>,
}

impl Cache {
    /// Validate a metadata/ETag pair without credentials or raw response storage.
    ///
    /// # Errors
    /// Rejects invalid candidates, oversized notes or invalid HTTP field values.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(in crate::app_update) fn validate(&self) -> Result<(), Error> {
        if self.verification != 1 {
            return Err(Error::StateSchema);
        }
        self.validate_fields()
    }

    /// Identify only the known legacy checksum policy after validating its old fields.
    ///
    /// # Errors
    /// Rejects corrupt fields and unknown future policies rather than resetting them.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(in crate::app_update) fn legacy(&self) -> Result<bool, Error> {
        if self.verification > 1 {
            return Err(Error::StateSchema);
        }
        self.validate_fields()?;
        Ok(self.verification == 0)
    }

    fn validate_fields(&self) -> Result<(), Error> {
        self.candidate.validate()?;
        if self.notes.len() > 16_384
            || self
                .notes
                .chars()
                .any(|value| value.is_control() && value != '\n' && value != '\r' && value != '\t')
        {
            return Err(Error::InvalidState);
        }
        if let Some(value) = &self.etag {
            if value.len() > 1024 || reqwest::header::HeaderValue::from_str(value).is_err() {
                return Err(Error::InvalidState);
            }
            let tag = value.strip_prefix("W/").unwrap_or(value);
            let opaque = tag
                .strip_prefix('"')
                .and_then(|tag| tag.strip_suffix('"'))
                .ok_or(Error::InvalidState)?;
            // RFC entity-tag syntax: one opaque tag, never a wildcard or tag list.
            if opaque
                .bytes()
                .any(|byte| byte < 0x21 || byte == 0x22 || byte == 0x7f)
            {
                return Err(Error::InvalidState);
            }
        }
        Ok(())
    }
}
