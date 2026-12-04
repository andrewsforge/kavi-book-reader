//! Versioned check bookkeeping, separate from native installation ownership.

pub(super) mod cache;
pub(super) mod candidate;
pub(super) mod deferred;
pub(super) mod window;

use super::error::Error;
use cache::Cache;
use deferred::Deferred;
use window::Window;

/// Maximum serialized check record size before typed decoding.
pub(super) const MAX_BYTES: usize = 32_768;

/// Rust-owned check/offer bookkeeping; it contains no native job or session IDs.
#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct State {
    /// Exact supported schema; unknown versions are never overwritten as defaults.
    pub schema: u32,
    /// Revision used to reject stale local writes.
    pub revision: u64,
    /// Last attempted check's wall time, not an in-process timer.
    #[serde(deserialize_with = "required_option")]
    pub last_attempt_ms: Option<u64>,
    /// Last successfully validated response's wall time.
    #[serde(deserialize_with = "required_option")]
    pub last_success_ms: Option<u64>,
    /// Automatic next-check window.
    #[serde(deserialize_with = "required_option")]
    pub next_check: Option<Window>,
    /// Server-imposed cooldown, which manual requests cannot ignore.
    #[serde(deserialize_with = "required_option")]
    pub server_cooldown: Option<Window>,
    /// Short persisted protection against repeated manual requests.
    #[serde(deserialize_with = "required_option")]
    pub manual_cooldown: Option<Window>,
    /// Bounded retry stage, not a serialized background task.
    pub failures: u8,
    /// Validated metadata and its optional conditional-request validator.
    #[serde(deserialize_with = "required_option")]
    pub cache: Option<Cache>,
    /// Version-specific Later decision.
    #[serde(deserialize_with = "required_option")]
    pub deferred: Option<Deferred>,
}

/// Decode a required nullable field without serde's implicit missing-field default.
///
/// # Errors
/// Propagates an invalid field value; the derive caller rejects an absent key.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) fn required_option<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::Deserialize<'de>,
{
    <Option<T> as serde::Deserialize>::deserialize(deserializer)
}

#[derive(serde::Deserialize)]
struct Schema {
    schema: u64,
}

impl State {
    ebook_engine::traceable_const! {
        /// An explicitly new updater record, never a fallback for unreadable data.
        #[must_use]
        #[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument(skip_all))]
        pub(super) fn empty() -> Self {
            Self { schema: 1, revision: 0, last_attempt_ms: None, last_success_ms: None,
                next_check: None, server_cooldown: None, manual_cooldown: None,
                failures: 0, cache: None, deferred: None }
        }
    }

    /// Decode and validate a bounded stored record without accepting unknown schemas.
    ///
    /// # Errors
    /// Distinguishes unsupported schemas from corrupt or oversized state.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(super) fn decode(value: &str) -> Result<Self, Error> {
        if value.is_empty() || value.len() > MAX_BYTES {
            return Err(Error::CorruptState);
        }
        // Read the version independently before applying this version's exact fields.
        let schema: Schema = serde_json::from_str(value).map_err(|_| Error::CorruptState)?;
        if schema.schema != 1 {
            return Err(Error::StateSchema);
        }
        let mut state: Self = serde_json::from_str(value).map_err(|_| Error::CorruptState)?;
        match state.cache.as_ref().map(Cache::legacy).transpose() {
            Ok(Some(true)) => state.cache = None,
            Ok(_) => {}
            Err(Error::StateSchema) => return Err(Error::StateSchema),
            Err(_) => return Err(Error::CorruptState),
        }
        state.validate().map_err(|error| {
            if error == Error::StateSchema {
                error
            } else {
                Error::CorruptState
            }
        })?;
        Ok(state)
    }

    /// Validate before both serialization and use of cached schedule/release facts.
    ///
    /// # Errors
    /// Rejects unknown schemas, unbounded fields and malformed metadata pairs.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(super) fn validate(&self) -> Result<(), Error> {
        if self.schema != 1 {
            return Err(Error::StateSchema);
        }
        if self.revision > 0x7fff_ffff_ffff_ffff
            || self.failures > 4
            || self
                .last_attempt_ms
                .is_some_and(|value| value > 0x7fff_ffff_ffff_ffff)
            || self
                .last_success_ms
                .is_some_and(|value| value > 0x7fff_ffff_ffff_ffff)
        {
            return Err(Error::InvalidState);
        }
        for window in [self.next_check.as_ref(), self.manual_cooldown.as_ref()]
            .into_iter()
            .flatten()
        {
            window.validate()?;
        }
        if let Some(window) = &self.server_cooldown {
            window.validate_server()?;
        }
        if let Some(cache) = &self.cache {
            cache.validate()?;
        }
        if let Some(deferred) = &self.deferred {
            deferred.validate()?;
        }
        Ok(())
    }

    /// Repair scheduling anchors after a wall-clock rollback without changing check history.
    ///
    /// A caller must commit a changed record before scheduling. Runtime code then
    /// converts the remaining durations to monotonic deadlines for this process.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(super) fn rebase(&mut self, now_ms: u64) -> bool {
        let mut changed = false;
        for window in [
            &mut self.next_check,
            &mut self.server_cooldown,
            &mut self.manual_cooldown,
        ]
        .into_iter()
        .flatten()
        {
            changed |= window.rebase(now_ms);
        }
        if let Some(deferred) = &mut self.deferred {
            changed |= deferred.window.rebase(now_ms);
        }
        changed
    }

    /// Remaining automatic delay observed at loading, not an immediate network action.
    #[cfg(feature = "perf_metrics")]
    #[must_use]
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(super) fn automatic_delay_ms(&self, now_ms: u64) -> u64 {
        self.next_check
            .as_ref()
            .map_or(0, |value| value.remaining_ms(now_ms))
            .max(
                self.server_cooldown
                    .as_ref()
                    .map_or(0, |value| value.remaining_ms(now_ms)),
            )
    }
}
