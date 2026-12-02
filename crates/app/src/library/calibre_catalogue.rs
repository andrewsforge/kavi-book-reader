//! Account scope for complete in-memory Calibre selections; no legacy catalogue writes.
//!
//! Logical keys feed cards/appearance/Recent; document keys feed positions/PDF fit.
//! Accepted reading metadata uses the ordered history writer, never filesystem scan rows.
//! Opening revalidates UUID routing; file/SMB exact-path semantics remain unchanged.

use dioxus::prelude::*;
use std::collections::BTreeMap;

pub mod browse;
pub mod deletion;

/// Changes are specific to one configured source, including same-URI account edits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Revision {
    /// Monotonic app-local source/account fence, never a credential-derived hash.
    pub epoch: u64,
    /// Credential records are currently being changed; no account may adopt metadata.
    pub changing: bool,
    /// Metadata refresh generation; unlike epoch, it does not change account authority.
    pub refresh: u64,
}

static REVISIONS: GlobalSignal<BTreeMap<u32, Revision>> = Signal::global(BTreeMap::new);

/// Reactive account fence for exactly one source; all cache data is session-owned.
#[must_use]
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn revision(id: u32) -> Revision {
    REVISIONS.read().get(&id).copied().unwrap_or_default()
}

/// Fence old requests before changing credentials and release the new revision afterwards.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn changing(id: u32, active: bool) {
    deletion::reset(id);
    let mut revisions = REVISIONS.write();
    let revision = revisions.entry(id).or_default();
    revision.epoch = revision.epoch.wrapping_add(1);
    revision.changing = active;
}

/// Refresh only one configured source; book appearance/positions and other sources are untouched.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn refresh(id: u32) {
    let mut values = REVISIONS.write();
    let value = values.entry(id).or_default();
    value.refresh = value.refresh.wrapping_add(1);
}
