//! A component-bound dialog identity; stale unmounts cannot release another owner.

use super::Owner;

/// One dialog instance, retained through its mounted component's lifetime.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Lease {
    pub(super) key: u64,
    pub(super) owner: Owner,
}

impl Lease {
    /// A unique DOM identifier independent of book, path, title and account data.
    #[must_use]
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn id(self) -> String {
        format!("kavi-modal-{}-{}", self.owner.tag(), self.key)
    }

    /// Register only after the actual dialog element has mounted.
    ///
    /// The Root owner retains queued requests, with existing critical dialogs ahead
    /// of the updater. Dropping this component removes only this exact lease.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn mount(self, cancel: dioxus::prelude::EventHandler<()>) {
        super::register(self, cancel);
    }
}
