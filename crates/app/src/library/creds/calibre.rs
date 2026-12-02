//! Typed Calibre credentials in a distinct OS-store namespace, never in `LibraryDef`.

mod platform;

use crate::library::backend::calibre::{error::Error, source::Source};
use serde::{Deserialize, Serialize};

/// Authentication inputs; only the protected credential store serializes this value.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Credentials {
    /// Account name, not part of an application locator or ordinary settings.
    pub user: String,
    /// Secret password; never instrument or log this field.
    pub password: String,
    kind: CredentialKind,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
enum CredentialKind {
    #[serde(rename = "calibre")]
    Calibre,
}

impl std::fmt::Debug for Credentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("CalibreCredentials(<redacted>)")
    }
}

impl Credentials {
    ebook_engine::traceable_const! {
    /// Own the form inputs and attach the explicit protected-record discriminator.
    #[must_use]
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn new(user: String, password: String) -> Self {
        Self {
            user,
            password,
            kind: CredentialKind::Calibre,
        }
    }
    }
    /// Validate bounded inputs before they are used in HTTP authentication.
    ///
    /// # Errors
    /// Rejects empty or oversized names and names unsafe for a Digest quoted field.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn validate(&self) -> Result<(), Error> {
        if self.user.trim().is_empty()
            || self.user.len() > 256
            || self.password.len() > 4096
            || self
                .user
                .chars()
                .any(|c| c.is_control() || matches!(c, '"' | '\\'))
        {
            return Err(Error::Authentication);
        }
        Ok(())
    }
}

fn key(uri: &str) -> Result<String, Error> {
    let source = Source::parse(uri)?;
    Ok(format!("calibre-credentials:{}", source.locator()))
}

/// Read protected credentials for exactly this source, distinguishing absence from failure.
/// Call on a blocking worker; no secrets enter tracing or ordinary settings.
///
/// # Errors
/// Reports unavailable/corrupt OS storage or an invalid locator.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn load(uri: &str) -> Result<Option<Credentials>, Error> {
    platform::read(&key(uri)?)?
        .map(|json| {
            let creds: Credentials = serde_json::from_str(&json).map_err(|_| Error::Storage)?;
            creds.validate().map_err(|_| Error::Storage)?;
            Ok(creds)
        })
        .transpose()
}

/// Write or remove credentials, then verify the stored result before saving configuration.
/// Call on a blocking worker. Open access has no fabricated account or password.
///
/// # Errors
/// Reports failed writes/removals/readback or invalid inputs; callers must not save a source.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn save(uri: &str, credentials: Option<&Credentials>) -> Result<(), Error> {
    let key = key(uri)?;
    if let Some(creds) = credentials {
        creds.validate()?;
        let json = serde_json::to_string(creds).map_err(|_| Error::Storage)?;
        platform::write(&key, &json)?;
    } else {
        platform::remove(&key)?;
    }
    if load(uri)?.as_ref() != credentials {
        return Err(Error::Storage);
    }
    Ok(())
}

/// Change an addressed credential record and retire its former source key.
/// The caller serializes configuration operations and retains this worker through completion.
///
/// # Errors
/// Reports storage failure. Failed writes/removals restore captured records; a failed
/// restoration is reported explicitly rather than claiming atomic OS-store behavior.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn replace(
    old_uri: Option<&str>,
    uri: &str,
    credentials: Option<&Credentials>,
) -> Result<(), Error> {
    let previous = load(uri)?;
    let old_uri = old_uri.filter(|old| *old != uri);
    let previous_old = old_uri.map(load).transpose()?.flatten();
    let change =
        save(uri, credentials).and_then(|()| old_uri.map_or(Ok(()), |old| save(old, None)));
    if let Err(error) = change {
        let restored_old = old_uri
            .map(|old| save(old, previous_old.as_ref()))
            .transpose();
        let restored_new = save(uri, previous.as_ref());
        if restored_old.is_err() || restored_new.is_err() {
            return Err(Error::StorageRecovery);
        }
        return Err(error);
    }
    Ok(())
}
