//! Addressed in-memory removals. They never invalidate source authentication or fetch a catalogue.

use super::Revision;
use crate::library::backend::calibre::deletion::Scope;
use dioxus::prelude::*;
use std::{collections::BTreeMap, sync::Arc};

static REMOVED: GlobalSignal<Arc<BTreeMap<String, Scope>>> =
    Signal::global(|| Arc::new(BTreeMap::new()));

/// Read the small runtime removal set, subscribing only the views that need addressed deltas.
#[must_use]
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn snapshot() -> Arc<BTreeMap<String, Scope>> {
    REMOVED.read().clone()
}

/// Check one completed deletion without subscribing an in-flight network resource.
#[must_use]
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn contains(logical: &str) -> bool {
    REMOVED.peek().contains_key(logical)
}

/// A source view sees only removals within its captured account/refresh lifetime.
#[must_use]
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn relevant(source: &crate::settings::LibraryDef, revision: Revision) -> Vec<String> {
    REMOVED
        .read()
        .iter()
        .filter(|(_, scope)| scope.source == *source && scope.revision == revision)
        .map(|(logical, _)| logical.clone())
        .collect()
}

/// Capture completed removals without subscribing network acquisition to deletion events.
#[must_use]
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn before_request(source: &crate::settings::LibraryDef, revision: Revision) -> Vec<String> {
    REMOVED
        .peek()
        .iter()
        .filter(|(_, scope)| scope.source == *source && scope.revision == revision)
        .map(|(logical, _)| logical.clone())
        .collect()
}

/// Publish one confirmed identity without touching source revision/refresh or credentials.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn publish(scope: Scope, logical: String) {
    let mut values = REMOVED.write();
    Arc::make_mut(&mut values).insert(logical, scope);
}

/// Retire old view deltas only after a successful newer Refresh is published.
/// Failed refreshes keep masking deleted cards in retained snapshots.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn acknowledge(source: &crate::settings::LibraryDef, revision: Revision) {
    let matches = |scope: &Scope| {
        scope.source == *source
            && scope.revision.epoch == revision.epoch
            && scope.revision.refresh < revision.refresh
    };
    if REMOVED.peek().values().any(matches) {
        Arc::make_mut(&mut REMOVED.write()).retain(|_, scope| !matches(scope));
    }
}

/// Retire a source's deltas when an account change invalidates all its retained views.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn reset(id: u32) {
    let mut values = REMOVED.write();
    if values.values().any(|scope| scope.source.id == id) {
        Arc::make_mut(&mut values).retain(|_, scope| scope.source.id != id);
    }
}
