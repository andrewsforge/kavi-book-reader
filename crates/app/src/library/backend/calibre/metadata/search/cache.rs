//! Persist only accepted human values, never membership routes or transport state.

use super::{Projection, VALUE_BYTES};
use crate::library::BookEntry;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// Backward-compatible local search fields of an actually opened book.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Cached {
    values: Vec<String>,
    complete: bool,
}

/// Normalized once per mounted Read snapshot, not once per keystroke.
pub struct Prepared {
    values: Vec<String>,
    /// False means some extended fields were never cached or could not be projected.
    pub complete: bool,
    /// Retained normalized bytes, for the aggregate search budget.
    pub bytes: usize,
}

impl Projection {
    /// Capture bounded human metadata without authenticated links or memberships.
    #[must_use]
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn cached(&self) -> Arc<Cached> {
        Arc::new(Cached {
            values: self.fields.iter().map(|field| field.raw.clone()).collect(),
            complete: self.complete,
        })
    }
}

impl Cached {
    /// Actual retained raw UTF-8 bytes, excluding transport fields that are never cached.
    #[must_use]
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn retained_bytes(&self) -> usize {
        self.values.iter().map(String::len).sum()
    }

    /// Normalize a bounded cached projection; invalid legacy fields fall back to the card.
    #[must_use]
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn prepare(value: Option<&Self>, card: &BookEntry) -> Prepared {
        let valid = value.filter(|value| {
            value
                .values
                .iter()
                .try_fold(0_usize, |sum, value| {
                    let sum = sum.checked_add(value.len())?;
                    (sum <= VALUE_BYTES && !value.is_empty() && !value.contains('\0'))
                        .then_some(sum)
                })
                .is_some()
        });
        let mut values = Vec::with_capacity(valid.map_or(5, |value| value.values.len()));
        if let Some(value) = valid {
            values.extend(
                value
                    .values
                    .iter()
                    .map(|value| ebook_engine::search::normalize_literal(value)),
            );
        } else {
            for value in [&card.title, &card.authors, &card.series] {
                values.push(ebook_engine::search::normalize_literal(value));
            }
            if let Some(index) = card.series_num {
                values.push(index.to_string());
            }
            // The physical cache knows its format from its existing path, not book contents.
            if !crate::library::backend::calibre::is_locator(&card.path) {
                if let Some(extension) = std::path::Path::new(&card.path)
                    .extension()
                    .and_then(|value| value.to_str())
                {
                    values.push(ebook_engine::search::normalize_literal(extension));
                }
            }
        }
        let bytes = values.iter().map(String::len).sum();
        Prepared {
            values,
            bytes,
            complete: valid.is_some_and(|value| value.complete),
        }
    }
}

impl Prepared {
    /// Match the already-normalized literal without network access or query grammar.
    #[must_use]
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn matches(&self, query: &str) -> bool {
        self.values.iter().any(|value| value.contains(query))
    }
}
