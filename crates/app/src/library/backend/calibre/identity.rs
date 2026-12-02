//! Logical book identity is separate from transport, formats, tags and account metadata.

use super::{error::Error, source::Source};

/// A canonical UUID-backed key, or an explicitly nonpersistent session-only ID.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BookIdentity {
    locator: String,
    persistent: bool,
}

impl BookIdentity {
    /// Validate a UUID without accepting titles, filenames or numeric-ID reuse as identity.
    ///
    /// # Errors
    /// Rejects malformed or nil UUIDs and zero book IDs.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn new(
        source: &Source,
        uuid: Option<&str>,
        id: u64,
        generation: u64,
    ) -> Result<Self, Error> {
        if id == 0 {
            return Err(Error::Compatibility);
        }
        let uuid = uuid.filter(|value| !value.trim().is_empty());
        let (suffix, persistent) = match uuid {
            Some(value) => {
                if value.len() != 36
                    || !value.bytes().enumerate().all(|(index, ch)| {
                        if matches!(index, 8 | 13 | 18 | 23) {
                            ch == b'-'
                        } else {
                            ch.is_ascii_hexdigit()
                        }
                    })
                    || value.bytes().all(|ch| matches!(ch, b'0' | b'-'))
                {
                    return Err(Error::Compatibility);
                }
                (format!("book/{}", value.to_ascii_lowercase()), true)
            }
            None => (format!("session/{generation}/{id}"), false),
        };
        Ok(Self {
            locator: format!("{}/{suffix}", source.locator()),
            persistent,
        })
    }

    /// Logical key for the card, appearance and Recent; never a download address.
    #[must_use]
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn locator(&self) -> &str {
        &self.locator
    }

    /// UUID-less entries cannot read/write durable appearance, positions or last-book state.
    #[must_use]
    pub const fn persistent(&self) -> bool {
        self.persistent
    }

    /// Stable representation key for position/PDF fitting; validators separately invalidate layout.
    ///
    /// # Errors
    /// Rejects invalid format names and nonpersistent session identities.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn document_key(&self, format: &str) -> Result<String, Error> {
        if !self.persistent || !valid_format(format) {
            return Err(Error::Compatibility);
        }
        Ok(format!(
            "{}/format/{}",
            self.locator,
            format.to_ascii_lowercase()
        ))
    }
}

pub(super) fn valid_format(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 256
        && value.trim() == value
        && !matches!(value, "." | "..")
        && !value
            .chars()
            .any(|ch| ch.is_control() || matches!(ch, '/' | '\\'))
}

/// Validated reading locator, separate from a server's numeric routing ID.
pub struct Locator {
    /// Configured source root.
    pub source: Source,
    /// Logical appearance/Recent key.
    pub logical: String,
    /// UUID, absent for session-only books.
    pub uuid: Option<String>,
    /// Routing hint for a nonpersistent catalogue card only.
    pub session_id: Option<u64>,
    /// Explicit representation, never silently substituted.
    pub format: Option<String>,
}

impl Locator {
    /// Decode a book or representation key without accepting transport URLs.
    ///
    /// # Errors
    /// Rejects invalid roots, identities and format suffixes.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn parse(value: &str) -> Result<Self, Error> {
        let (logical, format) = match value.rsplit_once("/format/") {
            Some((logical, format))
                if valid_format(format) && format == format.to_ascii_lowercase() =>
            {
                (logical, Some(format.to_owned()))
            }
            Some(_) => return Err(Error::Address),
            None => (value, None),
        };
        let (source, uuid, session_id) = if let Some((root, uuid)) = logical.rsplit_once("/book/") {
            let source = Source::parse(root)?;
            let identity = BookIdentity::new(&source, Some(uuid), 1, 0)?;
            if identity.locator() != logical {
                return Err(Error::Address);
            }
            (source, Some(uuid.to_owned()), None)
        } else if let Some((root, rest)) = logical.rsplit_once("/session/") {
            let source = Source::parse(root)?;
            let (generation, id) = rest.split_once('/').ok_or(Error::Address)?;
            let generation = generation.parse::<u64>().map_err(|_| Error::Address)?;
            let id = id.parse::<u64>().map_err(|_| Error::Address)?;
            if BookIdentity::new(&source, None, id, generation)?.locator() != logical {
                return Err(Error::Address);
            }
            (source, None, Some(id))
        } else {
            return Err(Error::Address);
        };
        Ok(Self {
            source,
            logical: logical.to_owned(),
            uuid,
            session_id,
            format,
        })
    }
}

/// Session-only locators must never read or write durable book state.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
#[must_use]
pub fn durable(value: &str) -> bool {
    !super::is_locator(value) || Locator::parse(value).is_ok_and(|key| key.uuid.is_some())
}
