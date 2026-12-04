//! Persisted check policy and suspend-aware waiting intervals for one root coordinator.

use super::{
    check::Status,
    error::Error,
    state::{window::Window, State},
};
use rustix::time::{clock_gettime, ClockId, Timespec};
use sha2::{Digest, Sha256};
use std::time::Duration;

/// The ordinary successful-check interval, also used for non-transient service outcomes.
pub(super) const DAY_MS: u64 = 24 * 60 * 60 * 1000;
/// Explicit checks share a short durable anti-repeat interval with automatic attempts.
pub(super) const MANUAL_MS: u64 = 60 * 1000;

/// Process-local policy clock: Android suspend counts, wall-clock adjustments do not.
#[derive(Clone, Debug)]
pub(super) struct Timeline {
    origin: Timespec,
    automatic: Duration,
    server: Duration,
    manual: Duration,
    deferred: Duration,
}

impl Timeline {
    /// Reconstruct remaining intervals only after loading or acknowledging a new record.
    #[must_use]
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(super) fn from_state(state: &State, now_ms: u64) -> Self {
        let remaining = |window: Option<&Window>| {
            Duration::from_millis(window.map_or(0, |value| value.remaining_ms(now_ms)))
        };
        Self {
            origin: clock_gettime(ClockId::Boottime),
            automatic: remaining(state.next_check.as_ref()),
            server: remaining(state.server_cooldown.as_ref()),
            manual: remaining(state.manual_cooldown.as_ref()),
            deferred: remaining(state.deferred.as_ref().map(|value| &value.window)),
        }
    }

    fn elapsed(&self) -> Duration {
        let now = clock_gettime(ClockId::Boottime);
        let elapsed = now
            .checked_sub(self.origin)
            .and_then(|value| Duration::try_from(value).ok());
        #[cfg(all(debug_assertions, feature = "trace_logs"))]
        if elapsed.is_none() {
            tracing::warn!("Updater boot clock moved backwards or returned an invalid duration");
        }
        // An invalid kernel clock must not shorten a saved server restriction.
        elapsed.unwrap_or_default()
    }

    /// Automatic admission respects both its own interval and every server restriction.
    #[must_use]
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(super) fn automatic_remaining(&self) -> Duration {
        self.automatic
            .max(self.server)
            .saturating_sub(self.elapsed())
    }

    /// A manual action bypasses the daily interval, not server restrictions or rapid repetition.
    #[must_use]
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(super) fn manual_remaining(&self) -> Duration {
        self.manual.max(self.server).saturating_sub(self.elapsed())
    }

    /// Distinguish a server restriction from a recent local result.
    #[must_use]
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(super) fn server_remaining(&self) -> Duration {
        self.server.saturating_sub(self.elapsed())
    }

    /// Start a deferral without resetting unrelated admission windows.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(super) fn defer(&mut self) {
        self.deferred = self.elapsed() + Duration::from_millis(DAY_MS);
    }

    /// Whether a matching automatic offer is still deferred in this process.
    #[must_use]
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(super) fn deferred(&self) -> bool {
        self.deferred > self.elapsed()
    }
}

/// Seed the daily window for an acknowledged pre-scheduler check, without inventing a GET.
///
/// A genuinely unused profile stays immediately due. Historical attempt timestamps
/// remain unchanged even when a backwards clock requires a fresh bounded anchor.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) fn initialize(state: &mut State, now_ms: u64) -> bool {
    if state.next_check.is_none() {
        if let Some(attempt) = state.last_attempt_ms {
            state.next_check = Some(Window {
                anchor_ms: attempt.min(now_ms),
                delay_ms: DAY_MS,
            });
            return true;
        }
    }
    false
}

/// Persist an admitted attempt and its conservative crash-recovery retry before network I/O.
///
/// Jitter is derived from this attempt's saved timestamp/revision, not the common
/// application version. It adds zero to ten percent and never shortens a server limit.
///
/// # Errors
/// Rejects an unrepresentable policy window before it can reach storage or HTTP.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) fn attempt(state: &mut State, now_ms: u64) -> Result<(), Error> {
    state.failures = state.failures.saturating_add(1).min(4);
    let hours = match state.failures {
        1 => 1,
        2 => 3,
        3 => 6,
        _ => 24,
    };
    let delay = hours * 60 * 60 * 1000;
    let mut digest = Sha256::new();
    digest.update(b"kavi-update-retry-v1");
    digest.update(now_ms.to_le_bytes());
    digest.update(state.revision.to_le_bytes());
    digest.update([state.failures]);
    let digest = digest.finalize();
    let mut bits = [0; 8];
    bits.copy_from_slice(&digest[..8]);
    let jitter = u64::from_le_bytes(bits) % (delay / 10 + 1);
    state.last_attempt_ms = Some(now_ms);
    state.next_check = Some(Window {
        anchor_ms: now_ms,
        delay_ms: delay + jitter,
    });
    state.manual_cooldown = Some(Window {
        anchor_ms: now_ms,
        delay_ms: MANUAL_MS,
    });
    state.validate()
}

/// Finalize cadence in the same durable transaction as the discovery result.
///
/// Transient failures and a lost foreground admission keep the bounded retry stage.
/// Stable service denials and invalid release data return to the ordinary daily cadence.
///
/// # Errors
/// Rejects invalid timestamps or policy fields before persistence.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) fn complete(
    state: &mut State,
    result: Result<Status, Error>,
    now_ms: u64,
) -> Result<(), Error> {
    let transient = matches!(
        result,
        Ok(Status::Throttled)
            | Err(Error::Network | Error::Timeout | Error::Worker | Error::NotReady)
    );
    if transient {
        if let Some(window) = &mut state.next_check {
            window.anchor_ms = now_ms;
        }
    } else {
        state.failures = 0;
        state.next_check = Some(Window {
            anchor_ms: now_ms,
            delay_ms: DAY_MS,
        });
    }
    state.validate()
}
