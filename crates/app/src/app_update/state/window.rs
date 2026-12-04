//! Bounded persisted wall-clock windows; no process-local deadline is serialized.

use super::super::error::Error;

const MAX_WALL_MS: u64 = 0x7fff_ffff_ffff_ffff;
const MAX_WINDOW_MS: u64 = 31 * 24 * 60 * 60 * 1000;

/// One persisted scheduling window, never a serialized process-local `Instant`.
#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::app_update) struct Window {
    /// Wall time when this window was established or safely rebased.
    pub anchor_ms: u64,
    /// Original bounded delay; scheduling policy must not silently shorten server limits.
    pub delay_ms: u64,
}

impl Window {
    /// Validate representable timestamps and a bounded persisted interval.
    ///
    /// # Errors
    /// Rejects overflow or intervals outside the storage contract.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(in crate::app_update) fn validate(&self) -> Result<(), Error> {
        self.validate_server()?;
        if self.delay_ms > MAX_WINDOW_MS {
            return Err(Error::InvalidState);
        }
        Ok(())
    }

    /// Validate a server-mandated interval without truncating it to local retry policy.
    ///
    /// # Errors
    /// Rejects unrepresentable wall-clock endpoints, but not a valid long server delay.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(in crate::app_update) fn validate_server(&self) -> Result<(), Error> {
        if self.anchor_ms > MAX_WALL_MS
            || self
                .anchor_ms
                .checked_add(self.delay_ms)
                .is_none_or(|value| value > MAX_WALL_MS)
        {
            return Err(Error::InvalidState);
        }
        Ok(())
    }

    ebook_engine::traceable_const! {
        /// Persist a new anchor after clock rollback without inventing a new check.
        ///
        /// The caller commits this repair once; reopening then consumes real elapsed
        /// wall time rather than restarting the full delay forever.
        #[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument(skip_all))]
        pub(in crate::app_update) fn rebase(&mut self, now_ms: u64) -> bool {
            if now_ms < self.anchor_ms {
                self.anchor_ms = now_ms;
                true
            } else {
                false
            }
        }
    }

    ebook_engine::traceable_const! {
        /// Remaining delay, capped by the original window even after clock rollback.
        #[must_use]
        #[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument(skip_all))]
        pub(in crate::app_update) fn remaining_ms(&self, now_ms: u64) -> u64 {
            self.delay_ms.saturating_sub(now_ms.saturating_sub(self.anchor_ms))
        }
    }
}
