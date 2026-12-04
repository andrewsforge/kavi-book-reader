//! Retained check feedback, distinct from the native installation transaction.

use super::super::{check::Status, error::Error, state::cache::Cache};

/// Explicit presentation commands that can be coalesced with the same queued intent.
#[derive(Clone, Copy, Eq, PartialEq)]
pub(in crate::app_update) enum Queued {
    Manual,
    ShowOperation,
}

/// Shared UI state survives Settings, book and reader-component lifetimes.
#[derive(Clone, Default)]
pub(in crate::app_update) struct View {
    /// A check owns the slot until its accepted workers actually finish.
    pub busy: bool,
    /// Whether a user explicitly joined the current check or requested this feedback.
    pub manual: bool,
    /// Process-local identity of an explicit action, including a reused check result.
    pub manual_sequence: u64,
    /// The matching command already in the bounded mailbox, not an accepted network job.
    pub queued: Option<Queued>,
    /// Advances only when a Later choice is durably acknowledged.
    pub later_ack: u64,
    /// True for retained feedback rather than a newly acknowledged network comparison.
    pub recent: bool,
    /// Remaining manual restriction when the last result was acknowledged.
    pub retry_wait_secs: Option<u64>,
    /// A service outcome and an error remain distinguishable from an absent result.
    pub result: Option<Result<Status, Error>>,
    /// A rejected UI action is distinct from the last check outcome or a durable Later acknowledgement.
    pub command_error: Option<Error>,
    /// A validated offer; writing it never mutates the native accepted candidate.
    pub offer: Option<Cache>,
}
