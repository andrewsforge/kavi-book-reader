//! Author-local series groups built only from accepted, exact membership records.

use super::ordering;
use crate::library::backend::calibre::metadata::Record;
use std::{collections::BTreeMap, sync::Arc};

/// One verified source-qualified series within the selected author's membership.
pub(super) struct Series {
    /// Exact route identity, never a label or a request to the global series scope.
    pub key: String,
    /// Original human label, rendered as text.
    pub name: String,
    /// Shared author records in stable numeric volume order.
    pub books: Vec<Arc<Record>>,
}

/// Prepared drawers and loose books; no source metadata or identity is rewritten.
pub(super) struct Author {
    /// Distinct routes remain separate even when their visible names are equal.
    pub series: Vec<Series>,
    /// Books without a consistent verified series remain visible here.
    pub books: Vec<Arc<Record>>,
}

impl Author {
    /// Prepare O(n log n) grouping and ordering once off the UI executor.
    /// Additional storage holds only group keys, title keys and shared references.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(super) fn new(records: &[Arc<Record>]) -> Self {
        let mut groups = BTreeMap::<&str, Series>::new();
        let mut books = Vec::with_capacity(records.len());
        for record in records {
            let mut memberships = record.search.members.iter().filter(|member| {
                member.kind == "series"
                    && !member.name.trim().is_empty()
                    && member.name == record.card.series
            });
            let first = memberships.next();
            let member = first.filter(|first| memberships.all(|next| next.url == first.url));
            if let Some(member) = member {
                let group = groups.entry(&member.url).or_insert_with(|| Series {
                    key: member.url.clone(),
                    name: member.name.clone(),
                    books: Vec::new(),
                });
                group.books.push(Arc::clone(record));
            } else {
                books.push(Arc::clone(record));
            }
        }
        let mut series = Vec::with_capacity(groups.len());
        for mut group in groups.into_values() {
            ordering::volumes(&mut group.books);
            series.push(group);
        }
        series.sort_by_cached_key(|group| group.name.trim().to_lowercase());
        ordering::title_volumes(&mut books);
        Self { series, books }
    }
}

impl PartialEq for Author {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}
