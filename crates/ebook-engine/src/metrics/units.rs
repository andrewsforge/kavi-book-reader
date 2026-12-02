//! Operation-owned measurements of complete styled text units.

use crate::html::units::{UNIT_CLOSE, UNIT_OPEN};
use serde::ser::SerializeStruct;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// Unit content without the shared ordinary-span wrapper, as transmitted.
fn inner(html: &str) -> Option<&str> {
    html.strip_prefix(UNIT_OPEN)?.strip_suffix(UNIT_CLOSE)
}

/// Length of `text` as a JSON string body.
fn json_len(text: &str) -> usize {
    text.bytes()
        .map(|byte| match byte {
            b'"' | b'\\' | b'\n' | b'\r' | b'\t' | 0x08 | 0x0c => 2,
            0..=0x1f => 6,
            _ => 1,
        })
        .sum()
}

/// One canonical unit and its effective presentation context.
///
/// Content/style equality, not source location, determines metric reuse. HTML is
/// produced by the engine's unit emitter, never supplied as raw author markup.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct UnitInput {
    /// Complete nested inline content in its ordinary inline output wrapper.
    pub html: String,
    /// Shared paragraph style, independent of the unit's source position.
    pub context: Arc<UnitContext>,
}

/// Shared effective ancestor context, transmitted once per distinct batch context.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize)]
pub struct UnitContext {
    /// Semantic ancestor shells, in outer-to-inner order.
    pub ancestors: Vec<String>,
    /// Closing tags paired with `ancestors`, in inner-to-outer order.
    pub closing: String,
    /// Footer context rather than body context.
    pub note: bool,
}

/// Measured advance and baseline-relative box extents, in CSS pixels.
#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
pub struct UnitExtent {
    /// Complete unit advance, including its own inline decoration.
    pub advance: f32,
    /// Box extent above the common baseline.
    pub ascent: f32,
    /// Box extent below the common baseline.
    pub descent: f32,
}

impl UnitExtent {
    fn valid(self) -> bool {
        [self.advance, self.ascent, self.descent]
            .iter()
            .all(|v| v.is_finite())
            && self.advance >= 0.0
            && self.ascent >= 0.0
            && self.descent >= 0.0
    }
}

/// One bounded set of distinct units not yet measured in this operation.
#[derive(Debug)]
pub struct UnitBatch {
    /// Monotonically increasing batch identity, encoded without JS integer loss.
    pub sequence: String,
    /// Exact request order; a reply must have one extent per input.
    pub inputs: Vec<UnitInput>,
}

impl Serialize for UnitBatch {
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        struct Input<'a> {
            context: usize,
            html: &'a str,
        }
        let mut contexts = Vec::<&UnitContext>::new();
        let mut inputs = Vec::with_capacity(self.inputs.len());
        for input in &self.inputs {
            let context = contexts
                .iter()
                .position(|old| *old == input.context.as_ref())
                .unwrap_or_else(|| {
                    contexts.push(&input.context);
                    contexts.len() - 1
                });
            // The shared ordinary-span wrapper is restored by the measurer.
            let html = inner(&input.html)
                .ok_or_else(|| serde::ser::Error::custom("Text unit without its unit wrapper"))?;
            inputs.push(Input { context, html });
        }
        let mut out = serializer.serialize_struct("UnitBatch", 3)?;
        out.serialize_field("sequence", &self.sequence)?;
        out.serialize_field("contexts", &contexts)?;
        out.serialize_field("inputs", &inputs)?;
        out.end()
    }
}

/// A complete reply; stale/error outcomes are handled by the channel owner.
#[derive(Debug, Deserialize)]
pub struct UnitReply {
    /// Must match the outstanding batch identity exactly.
    pub sequence: String,
    /// Extents in the request's exact order.
    pub extents: Vec<UnitExtent>,
}

/// In-memory cache belonging to one source/layout operation.
///
/// Dropping the operation drops both verified and pending inputs. There is no
/// disk schema, fallback width, environment identity or partial acceptance.
#[derive(Default)]
pub struct UnitMetrics {
    measured: HashMap<UnitInput, UnitExtent>,
    pending: Option<UnitBatch>,
    sequence: u64,
}

impl UnitMetrics {
    /// Find a verified complete-unit result. `None` means measurement is required.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    #[must_use]
    pub fn get(&self, input: &UnitInput) -> Option<UnitExtent> {
        self.measured.get(input).copied()
    }

    /// Request missing distinct inputs, bounded by count and encoded text bytes.
    ///
    /// One indivisible over-budget unit is allowed to make progress. A pending
    /// batch must be accepted or its owner dropped before another can be issued.
    ///
    /// # Errors
    /// Rejects overlapping requests, zero budgets or an exhausted sequence.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn request<'a>(
        &mut self,
        inputs: impl IntoIterator<Item = &'a UnitInput>,
        count: usize,
        bytes: usize,
    ) -> Result<Option<&UnitBatch>, &'static str> {
        if self.pending.is_some() || count == 0 || bytes == 0 {
            return Err("Invalid or overlapping text measurement batch");
        }
        let mut distinct = Vec::<&UnitInput>::new();
        let mut seen = HashSet::<&UnitInput>::new();
        let mut contexts = HashSet::<&UnitContext>::new();
        let mut size: usize = 128;
        for input in inputs {
            if self.measured.contains_key(input) || seen.contains(input) {
                continue;
            }
            let context_bytes = if contexts.contains(input.context.as_ref()) {
                0
            } else {
                json_len(&input.context.closing)
                    + input
                        .context
                        .ancestors
                        .iter()
                        .map(|shell| json_len(shell) + 3)
                        .sum::<usize>()
                    + 48
            };
            // The exact encoded size of the transmitted record.
            let cost = inner(&input.html)
                .map_or_else(|| input.html.len().saturating_mul(6), json_len)
                .saturating_add(context_bytes)
                .saturating_add(32);
            if !distinct.is_empty()
                && (distinct.len() >= count || size.saturating_add(cost) > bytes)
            {
                break;
            }
            seen.insert(input);
            contexts.insert(input.context.as_ref());
            distinct.push(input);
            size = size.saturating_add(cost);
        }
        if distinct.is_empty() {
            return Ok(None);
        }
        self.sequence = self
            .sequence
            .checked_add(1)
            .ok_or("Text measurement sequence exhausted")?;
        self.pending = Some(UnitBatch {
            sequence: self.sequence.to_string(),
            inputs: distinct.into_iter().cloned().collect(),
        });
        Ok(self.pending.as_ref())
    }

    /// Number of distinct verified inputs.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    #[must_use]
    pub fn len(&self) -> usize {
        self.measured.len()
    }

    /// Order-independent digest of every verified input and its exact extent,
    /// for the identity of a completed layout.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    #[must_use]
    pub fn digest(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        self.measured.iter().fold(0_u64, |sum, (input, extent)| {
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            input.hash(&mut hasher);
            extent.advance.to_bits().hash(&mut hasher);
            extent.ascent.to_bits().hash(&mut hasher);
            extent.descent.to_bits().hash(&mut hasher);
            sum.wrapping_add(hasher.finish())
        })
    }

    /// Whether no input has been verified.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.measured.is_empty()
    }

    /// Validate the entire reply before accepting any of its widths.
    ///
    /// # Errors
    /// Rejects missing, mismatched or non-finite replies without accepting any entry.
    /// An error terminates the operation; its owner must drop this cache, not retry it.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn accept(&mut self, reply: UnitReply) -> Result<(), &'static str> {
        let batch = self
            .pending
            .as_ref()
            .ok_or("Unexpected text measurement reply")?;
        let same_sequence = reply.sequence == batch.sequence;
        let complete = reply.extents.len() == batch.inputs.len();
        if !same_sequence || !complete || reply.extents.iter().any(|value| !value.valid()) {
            return Err("Invalid text measurement reply");
        }
        let batch = self
            .pending
            .take()
            .ok_or("Unexpected text measurement reply")?;
        self.measured
            .extend(batch.inputs.into_iter().zip(reply.extents));
        Ok(())
    }
}
