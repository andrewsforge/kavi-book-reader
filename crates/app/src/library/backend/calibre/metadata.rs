//! Typed, bounded Calibre metadata mapped to exactly one logical shelf card.

pub mod search;

use super::{
    categories::rating::Rating,
    client::session::Session,
    error::Error,
    identity::{valid_format, BookIdentity},
    source::Source,
};
use crate::library::{BookEntry, CoverSrc, CACHE_SCHEMA};
use serde::{Deserialize, Deserializer};
use std::collections::BTreeMap;

/// Available server representation; its URL is validated but never fetched for browsing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Format {
    /// Normalized server format name, not a fabricated card filename extension.
    pub name: String,
    /// Validated selected-format acquisition link.
    pub url: Option<String>,
    /// Metadata byte length, if the server supplied it.
    pub size: Option<u64>,
    /// Metadata modification time; an actual acquisition validator remains required in T-004.
    pub modified: Option<u64>,
    /// A supported representation, or a container requiring explicit validation later.
    pub supported: bool,
    /// Stable position/PDF-fit key, absent for a UUID-less session card.
    pub document_key: Option<String>,
}

/// One metadata record with a logical key and all representations kept outside BookEntry.path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    /// Server routing ID must be revalidated against this UUID before applying reading state.
    pub id: u64,
    /// Identity policy shared by all tags and formats.
    pub identity: BookIdentity,
    /// Existing shelf projection, never persisted through the filesystem scan contract.
    pub card: BookEntry,
    /// Complete supported/unsupported format choices.
    pub formats: Vec<Format>,
    /// Original tag text for the following virtual-folder ticket.
    pub tags: Vec<String>,
    /// Validated preview route, never directly exposed to the `WebView` with credentials.
    pub thumbnail: Option<String>,
    /// Fractional series positions are retained, not rounded to another volume.
    pub series_index: Option<String>,
    /// API book score, preserving half stars independently of rounded category labels.
    pub rating: Option<Rating>,
    /// Bounded normalized metadata and exact API memberships, never book contents.
    pub search: search::Projection,
    retained: usize,
}

impl Record {
    pub(super) fn apply_language_names(&mut self, names: Option<&BTreeMap<String, String>>) {
        self.search.apply_language_names(names);
        self.retained = self.measure_retained();
    }
    ebook_engine::traceable_const! {
    /// Actual retained UTF-8 text bytes, not an RSS or performance estimate.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(crate) fn retained_text_bytes(&self) -> usize {
        self.retained
    }
    }

    fn measure_retained(&self) -> usize {
        let mut size = self.card.path.len()
            + self.card.title.len()
            + self.card.authors.len()
            + self.card.series.len();
        size += self.identity.locator().len();
        size += self.tags.iter().map(String::len).sum::<usize>();
        size += self.thumbnail.as_ref().map_or(0, String::len);
        size += self.series_index.as_ref().map_or(0, String::len);
        for format in &self.formats {
            size += format.name.len()
                + format.url.as_ref().map_or(0, String::len)
                + format.document_key.as_ref().map_or(0, String::len);
        }
        size + self.search.retained_bytes()
    }
}

#[derive(Deserialize)]
pub(super) struct RawBook {
    application_id: Option<u64>,
    uuid: Option<String>,
    title: Option<String>,
    authors: Option<Vec<Option<String>>>,
    tags: Option<Vec<Option<String>>>,
    series: Option<String>,
    series_index: Option<f64>,
    rating: Option<serde_json::Value>,
    thumbnail: Option<String>,
    formats: Option<Vec<String>>,
    main_format: Option<BTreeMap<String, Option<String>>>,
    other_formats: Option<BTreeMap<String, Option<String>>>,
    format_metadata: Option<BTreeMap<String, Option<RawFormat>>>,
    #[serde(flatten)]
    search: search::Raw,
}

impl RawBook {
    pub(super) fn has_languages(&self) -> bool {
        self.search.has_languages()
    }
    /// Revalidated numeric routing ID of a UUID-resolved record.
    pub(super) const fn routing_id(&self) -> Option<u64> {
        self.application_id
    }
}

/// A malformed individual record stays unavailable without discarding its valid neighbours.
/// Decoding still runs inside Session's bounded blocking JSON worker.
pub(super) struct RawRecord(pub Option<RawBook>);

impl<'de> Deserialize<'de> for RawRecord {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = serde_json::Value::deserialize(deserializer)?;
        Ok(Self(serde_json::from_value(value).ok()))
    }
}

#[derive(Deserialize)]
struct RawFormat {
    size: Option<u64>,
    mtime: Option<String>,
}

fn text(value: &str) -> bool {
    value.len() <= 8192 && !value.chars().any(|ch| ch == '\0')
}

pub(super) fn record(
    raw: &RawBook,
    id: u64,
    source: &Source,
    session: &Session,
    library_id: u32,
    generation: u64,
) -> Result<Record, Error> {
    if raw.application_id.is_some_and(|returned| returned != id) {
        return Err(Error::Compatibility);
    }
    let identity = BookIdentity::new(source, raw.uuid.as_deref(), id, generation)?;
    let representations = representations(raw, id, source, session, &identity)?;
    let title = raw
        .title
        .clone()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| crate::i18n::tr("calibre.untitled"));
    let authors = strings(raw.authors.clone(), false)?.join(", ");
    // Membership validation keeps the original tag text, including meaningful whitespace.
    let tags = strings(raw.tags.clone(), true)?;
    let series = raw.series.clone().unwrap_or_default();
    if !text(&title) || !text(&series) {
        return Err(Error::Compatibility);
    }
    let series_index = raw
        .series_index
        .filter(|index| index.is_finite() && *index >= 0.0)
        .map(|index| index.to_string());
    let thumbnail = raw
        .thumbnail
        .clone()
        .map(|url| preview_url(session, &url, id, source))
        .transpose()?;
    let card = BookEntry {
        path: identity.locator().to_owned(),
        title,
        authors,
        series,
        series_num: None,
        cover_url: None,
        pdf_enriched: true,
        cover_src: CoverSrc::None,
        folder: String::new(),
        mtime: 0,
        size: 0,
        last_open: 0,
        library_id,
        cache_v: CACHE_SCHEMA,
    };
    let mut record = Record {
        id,
        identity,
        card,
        formats: representations,
        tags,
        thumbnail,
        series_index,
        rating: raw
            .rating
            .as_ref()
            .and_then(serde_json::Value::as_f64)
            .and_then(Rating::from_stars),
        search: search::Projection::empty(),
        retained: 0,
    };
    record.search = search::prepare(raw, &record, source, session);
    record.retained = record.measure_retained();
    Ok(record)
}

fn strings(
    values: Option<Vec<Option<String>>>,
    preserve_blank: bool,
) -> Result<Vec<String>, Error> {
    let values = values.unwrap_or_default();
    if values.len() > 256 {
        return Err(Error::Compatibility);
    }
    let mut result = Vec::with_capacity(values.len());
    for value in values.into_iter().flatten() {
        if !text(&value) {
            return Err(Error::Compatibility);
        }
        if !value.is_empty() && (preserve_blank || !value.trim().is_empty()) {
            result.push(value);
        }
    }
    Ok(result)
}

pub(super) fn preview_url(
    session: &Session,
    value: &str,
    id: u64,
    source: &Source,
) -> Result<String, Error> {
    validate_get_url(session, value, id, source, &["thumb", "cover"])
}

fn format_url(
    session: &Session,
    value: &str,
    id: u64,
    source: &Source,
    formats: &[&str],
) -> Result<String, Error> {
    validate_get_url(session, value, id, source, formats)
}

fn validate_get_url(
    session: &Session,
    value: &str,
    id: u64,
    source: &Source,
    formats: &[&str],
) -> Result<String, Error> {
    let url = session.resolve(value)?;
    let expected = formats
        .iter()
        .map(|format| session.endpoint(&["get", format, &id.to_string(), source.library()]))
        .collect::<Result<Vec<_>, _>>()?;
    // Compare decoded segments, not the entire path: encoded separators cannot cross a boundary.
    if !expected.iter().any(
        |expected| match (url.path_segments(), expected.path_segments()) {
            (Some(actual), Some(expected))
                if actual.clone().count() == expected.clone().count() =>
            {
                actual.zip(expected).all(|(actual, expected)| {
                    match (
                        percent_encoding::percent_decode_str(actual).decode_utf8(),
                        percent_encoding::percent_decode_str(expected).decode_utf8(),
                    ) {
                        (Ok(actual), Ok(expected)) => actual == expected,
                        _ => false,
                    }
                })
            }
            _ => false,
        },
    ) {
        return Err(Error::Compatibility);
    }
    Ok(url.to_string())
}

fn representations(
    raw: &RawBook,
    id: u64,
    source: &Source,
    session: &Session,
    identity: &BookIdentity,
) -> Result<Vec<Format>, Error> {
    let formats = raw.formats.as_deref().unwrap_or_default();
    if formats.len() > 32 {
        return Err(Error::Compatibility);
    }
    let empty = BTreeMap::new();
    let main = raw.main_format.as_ref().unwrap_or(&empty);
    let other = raw.other_formats.as_ref().unwrap_or(&empty);
    let empty_metadata = BTreeMap::new();
    let metadata = raw.format_metadata.as_ref().unwrap_or(&empty_metadata);
    let mut representations = Vec::with_capacity(formats.len());
    for format in formats {
        if !valid_format(format) {
            return Err(Error::Compatibility);
        }
        let name = format.to_lowercase();
        if representations
            .iter()
            .any(|existing: &Format| existing.name == name)
        {
            continue;
        }
        let url = main
            .get(&name)
            .or_else(|| main.get(format))
            .or_else(|| other.get(&name))
            .or_else(|| other.get(format))
            .and_then(Option::as_ref)
            .map(|url| format_url(session, url, id, source, &[&name, format]))
            .transpose()?;
        let meta = metadata
            .get(&name)
            .or_else(|| metadata.get(format))
            .and_then(Option::as_ref);
        let modified = meta
            .and_then(|meta| meta.mtime.as_deref())
            .map(|value| {
                chrono::DateTime::parse_from_rfc3339(value)
                    .ok()
                    .and_then(|time| u64::try_from(time.timestamp()).ok())
                    .ok_or(Error::Compatibility)
            })
            .transpose()?;
        let supported = matches!(
            name.as_str(),
            "fb2" | "epub" | "pdf" | "fb3" | "md" | "markdown" | "txt" | "zip"
        );
        let document_key = if identity.persistent() {
            Some(identity.document_key(&name)?)
        } else {
            None
        };
        representations.push(Format {
            name,
            url,
            size: meta.and_then(|meta| meta.size),
            modified,
            supported,
            document_key,
        });
    }

    Ok(representations)
}
