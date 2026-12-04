//! Validated metadata of this installed Android package, never Cargo metadata.

use super::error::Error;

/// Maximum UTF-8 response size accepted before decoding native metadata.
pub(super) const MAX_RESPONSE_BYTES: usize = 8192;
const MAX_SIGNERS: usize = 16;
const MAX_ANDROID_INT: u32 = 0x7fff_ffff;
const RELEASE_SIGNER: &str = "40b407cc5dbb9df7de0a8999be23d2105e300219244982a4817141bdd6186974";

/// A bounded package identity returned by Android's own `PackageManager`.
#[derive(Clone, Debug, Eq, PartialEq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct InstalledIdentity {
    /// The application's installed package name, not a caller-selected package.
    pub package_name: String,
    /// The actual installed manifest version name.
    pub version_name: String,
    /// The actual nonnegative Android long version code.
    pub version_code: u64,
    /// Android's current runtime API level.
    pub runtime_sdk: u32,
    /// The installed application's minimum supported API level.
    pub min_sdk: u32,
    /// The installed application's target API level; not an installation grant.
    pub target_sdk: u32,
    /// Sorted, distinct SHA-256 fingerprints of the current APK signers.
    pub signers: Vec<String>,
}

#[derive(serde::Deserialize)]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
enum Reply {
    Ok { identity: InstalledIdentity },
    Error { code: Error },
}

impl InstalledIdentity {
    /// Check the exact distribution identity, not merely a nonempty signing lineage.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(super) fn release_signed(&self) -> bool {
        matches!(self.signers.as_slice(), [signer] if signer == RELEASE_SIGNER)
    }

    /// Decode one bounded native response and validate its package/version/signers.
    ///
    /// # Errors
    /// Returns a typed native failure or rejects oversized, malformed or invalid
    /// metadata. Certificate fingerprints describe the current package; they are
    /// not a substitute for verifying a future downloaded APK.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(super) fn decode(payload: &str) -> Result<Self, Error> {
        if payload.is_empty() || payload.len() > MAX_RESPONSE_BYTES {
            return Err(Error::InvalidResponse);
        }
        let mut identity =
            match serde_json::from_str(payload).map_err(|_| Error::InvalidResponse)? {
                Reply::Ok { identity } => identity,
                Reply::Error { code } => return Err(code),
            };
        if identity.package_name != "app.kavi.reader"
            || identity.version_name.is_empty()
            || identity.version_name.len() > 128
            || identity.version_name.chars().any(char::is_control)
            || identity.version_name.trim() != identity.version_name
            || identity.version_code > 0x7fff_ffff_ffff_ffff
            || identity.runtime_sdk < 24
            || identity.runtime_sdk > MAX_ANDROID_INT
            || identity.min_sdk < 24
            || identity.min_sdk > MAX_ANDROID_INT
            || identity.min_sdk > identity.runtime_sdk
            || identity.target_sdk == 0
            || identity.target_sdk > MAX_ANDROID_INT
            || identity.signers.is_empty()
            || identity.signers.len() > MAX_SIGNERS
            || identity.signers.iter().any(|signer| {
                signer.len() != 64 || !signer.bytes().all(|byte| byte.is_ascii_hexdigit())
            })
        {
            return Err(Error::InvalidIdentity);
        }
        for signer in &mut identity.signers {
            signer.make_ascii_lowercase();
        }
        identity.signers.sort_unstable();
        if identity.signers.windows(2).any(|pair| pair[0] == pair[1]) {
            return Err(Error::InvalidIdentity);
        }
        Ok(identity)
    }
}
