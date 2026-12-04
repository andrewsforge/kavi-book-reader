//! The existing critical dialogs and the foreground updater share one input owner.

/// Dialog roles supported by the reader; this is not a navigation stack.
#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Owner {
    /// A physical or remote deletion confirmation, including a locked operation.
    Deletion,
    /// Format selection or a retained-reader transfer status.
    Format,
    /// An update offer or the progress of its accepted operation.
    Update,
}

impl Owner {
    ebook_engine::traceable_const! {
        /// Stable ASCII role used only to construct private DOM identifiers.
        #[must_use]
        #[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument(skip_all))]
        pub(super) fn tag(self) -> &'static str {
            match self {
                Self::Deletion => "deletion",
                Self::Format => "format",
                Self::Update => "update",
            }
        }
    }
}
