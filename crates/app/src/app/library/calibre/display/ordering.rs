//! Stable volume ordering, independent of server title-sort keys.

use crate::library::backend::calibre::metadata::Record;
use std::{cmp::Ordering, sync::Arc};

fn position(record: &Record) -> Option<f64> {
    record
        .series_index
        .as_deref()
        .and_then(|value| value.parse::<f64>().ok())
        .filter(|value| value.is_finite() && *value >= 0.0)
        .map(f64::abs)
}

fn compare(a: Option<f64>, b: Option<f64>) -> Ordering {
    match (a, b) {
        (Some(a), Some(b)) => a.total_cmp(&b),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}

/// Sort explicit volume positions numerically, with unknown positions last.
/// Equal positions retain server order. Runs on the bounded projection worker.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) fn volumes(records: &mut [Arc<Record>]) {
    records.sort_by(|a, b| compare(position(a), position(b)));
}

/// Preserve plain-book order; order meaningful volume distinctions by title/number.
/// Cached title keys bound normalization to once per record, not each comparison.
/// This stable O(n log n) pass does not infer titles or allocate book payloads.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) fn title_volumes(records: &mut Vec<Arc<Record>>) {
    let mut positions = records.iter().filter_map(|record| position(record));
    let Some(first) = positions.next() else {
        return;
    };
    if !positions.any(|value| value.total_cmp(&first) != Ordering::Equal) {
        return;
    }
    // Move shared references into sortable rows; the metadata itself is never copied.
    let mut rows = Vec::with_capacity(records.len());
    for record in records.drain(..) {
        rows.push((
            record.card.title.trim().to_lowercase(),
            position(&record),
            record,
        ));
    }
    rows.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| compare(a.1, b.1)));
    records.extend(rows.into_iter().map(|(_, _, record)| record));
}
