//! Keep recovery behind the existing reader startup and native journal owners.

use super::{identity::InstalledIdentity, journal::operation::Operation, transaction::Controls};
use dioxus::prelude::*;

/// Delay the one existing startup open while native state is loading or may still replace the app.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn use_reader_wait() -> Memo<bool> {
    let view = use_context::<Controls>().view;
    use_memo(move || {
        let state = view.read();
        state.journal.is_none() || state.install_blocked()
    })
}

/// The retained package facts must still corroborate a native installed receipt.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) fn installed_covers(installed: &InstalledIdentity, operation: &Operation) -> bool {
    installed.release_signed() && installed.version_code >= operation.candidate.version_code
}
