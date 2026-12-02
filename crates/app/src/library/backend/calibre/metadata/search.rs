//! Bounded human metadata, exact memberships and once-normalized literal search values.

pub mod cache;
mod html;
mod members;
mod values;

use super::{RawBook, Record};
use crate::library::backend::calibre::{
    categories::{self, Kind},
    client::session::Session,
    source::Source,
    tags,
};
use serde::Deserialize;
use std::collections::BTreeMap;

const VALUE_BYTES: usize = 1_048_576;

/// Raw and normalized human values are both retained and included in the scope budget.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Field {
    raw: String,
    normalized: String,
}

/// Verified original category membership, not a guessed name equality.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Member {
    /// Category machine key, including tags.
    pub kind: String,
    /// Original metadata name, used only for an API-declared hierarchical branch.
    pub name: String,
    /// Fully source-qualified exact membership link.
    pub url: String,
}

/// Searchable projection stays outside physical `BookEntry` and disk catalogues.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Projection {
    fields: Vec<Field>,
    bytes: usize,
    raw_bytes: usize,
    languages: Vec<String>,
    /// Validated memberships provided by `category_urls=true`.
    pub members: Vec<Member>,
    /// False preserves the card but forbids claiming complete search coverage.
    pub complete: bool,
    /// False forbids deriving complete category membership from this record.
    pub memberships_complete: bool,
}

#[derive(Deserialize, Default)]
pub(super) struct Raw {
    publisher: Option<serde_json::Value>,
    languages: Option<serde_json::Value>,
    language_names: Option<serde_json::Value>,
    comments: Option<serde_json::Value>,
    pubdate: Option<serde_json::Value>,
    timestamp: Option<serde_json::Value>,
    last_modified: Option<serde_json::Value>,
    identifiers: Option<serde_json::Value>,
    user_metadata: Option<serde_json::Value>,
    category_urls: Option<serde_json::Value>,
}

impl Raw {
    pub(super) fn has_languages(&self) -> bool {
        self.languages
            .as_ref()
            .and_then(serde_json::Value::as_array)
            .is_some_and(|values| !values.is_empty())
    }
}

impl Projection {
    pub(super) fn empty() -> Self {
        Self {
            fields: Vec::with_capacity(24),
            bytes: 0,
            raw_bytes: 0,
            languages: Vec::new(),
            members: Vec::with_capacity(8),
            complete: true,
            memberships_complete: true,
        }
    }
    pub(super) fn apply_language_names(&mut self, names: Option<&BTreeMap<String, String>>) {
        let languages = std::mem::take(&mut self.languages);
        for code in languages {
            if let Some(name) = names.and_then(|names| names.get(&code)) {
                self.add(name.clone());
            } else {
                self.complete = false;
            }
        }
    }
    /// Match a normalized literal substring; no regex, server grammar or content-language filter.
    #[must_use]
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn matches(&self, query: &str) -> bool {
        self.fields
            .iter()
            .any(|field| field.normalized.contains(query))
    }

    /// Every retained raw/normalized string and membership participates in the 128MiB budget.
    #[must_use]
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn retained_bytes(&self) -> usize {
        self.bytes + self.languages.iter().map(String::len).sum::<usize>()
    }

    fn add(&mut self, value: String) {
        if self.raw_bytes.saturating_add(value.len()) > VALUE_BYTES || value.contains('\0') {
            self.complete = false;
            return;
        }
        if !value.is_empty() {
            let normalized = ebook_engine::search::normalize_literal(&value);
            self.raw_bytes += value.len();
            self.bytes += value.len() + normalized.len();
            self.fields.push(Field {
                raw: value,
                normalized,
            });
        }
    }

    fn human(&mut self, value: &serde_json::Value, depth: usize) {
        if depth > 16 {
            self.complete = false;
            return;
        }
        match value {
            serde_json::Value::Null => {}
            serde_json::Value::String(value) => self.add(value.clone()),
            serde_json::Value::Bool(value) => self.add(value.to_string()),
            serde_json::Value::Number(value) => self.add(value.to_string()),
            serde_json::Value::Array(values) => {
                for value in values {
                    self.human(value, depth + 1);
                }
            }
            serde_json::Value::Object(values) => {
                for value in values.values() {
                    self.human(value, depth + 1);
                }
            }
        }
    }
}

pub(super) fn prepare(
    raw: &RawBook,
    record: &Record,
    source: &Source,
    session: &Session,
) -> Projection {
    let mut output = Projection::empty();
    for value in [&raw.title, &raw.series].into_iter().flatten() {
        output.add(value.clone());
    }
    for value in raw.authors.iter().flatten().flatten() {
        output.add(value.clone());
    }
    for value in record
        .tags
        .iter()
        .chain(record.formats.iter().map(|format| &format.name))
    {
        output.add(value.clone());
    }
    if let Some(value) = raw.series_index.filter(|value| value.is_finite()) {
        output.add(value.to_string());
    }
    if let Some(value) = &raw.rating {
        if value.is_number() {
            output.add(value.to_string());
            if record.rating.is_none() {
                output.complete = false;
            }
        } else if !value.is_null() {
            output.complete = false;
        }
    }
    let fields = &raw.search;
    if let Some(values) = fields
        .languages
        .as_ref()
        .and_then(serde_json::Value::as_array)
    {
        output.languages.extend(
            values
                .iter()
                .filter_map(serde_json::Value::as_str)
                .map(str::to_owned),
        );
    }
    if let Some(value) = &fields.publisher {
        if value.is_string() {
            output.human(value, 0);
        } else if !value.is_null() {
            output.complete = false;
        }
    }
    for value in [&fields.languages, &fields.language_names]
        .into_iter()
        .flatten()
    {
        if value.is_array()
            && value
                .as_array()
                .is_some_and(|items| items.iter().all(serde_json::Value::is_string))
        {
            output.human(value, 0);
        } else if !value.is_null() {
            output.complete = false;
        }
    }
    dates(&mut output, fields);
    values::extended(&mut output, fields);
    members::prepare(&mut output, raw, record, source, session);
    output.bytes += output
        .members
        .iter()
        .map(|member| member.kind.len() + member.name.len() + member.url.len())
        .sum::<usize>();
    output
}

fn dates(output: &mut Projection, fields: &Raw) {
    for value in [&fields.pubdate, &fields.timestamp, &fields.last_modified]
        .into_iter()
        .flatten()
    {
        if let Some(value) = value
            .as_str()
            .filter(|value| !matches!(*value, "None" | ""))
        {
            if chrono::DateTime::parse_from_rfc3339(value).is_ok()
                || chrono::NaiveDate::parse_from_str(value, "%Y-%m-%d").is_ok()
            {
                output.add(value.to_owned());
            } else {
                output.complete = false;
            }
        } else if !value.is_null() && value.as_str().is_none() {
            output.complete = false;
        }
    }
}
