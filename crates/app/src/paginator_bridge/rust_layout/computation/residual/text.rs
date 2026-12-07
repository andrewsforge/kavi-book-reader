//! Shared source and wire bounds for producing and rechecking the residual.

use crate::pagination_cache::snapshot::residual::BlockRef;
use ebook_engine::metrics::units::{UnitContext, UnitInput};
use ebook_engine::source::SourceIndex;
use std::collections::HashMap;
use std::sync::Arc;

pub(in super::super) const MAX_TEXT_BYTES: usize = 3 * 1024 * 1024;
pub(in super::super) const MAX_TEXT_EXCHANGES: usize = 64;

// Leave room for complete records at the end of each batch; never depend on
// the ordinary measurer's allowance for one indivisible over-budget unit.
const MAX_DEMAND_BYTES: usize = 8_192;

pub(in super::super) fn source_slot(index: &SourceIndex, block: BlockRef) -> Option<usize> {
    let slot = index.block_index(block.scope(), block.1)?;
    let source = &index.blocks[slot];
    let end = index
        .blocks
        .get(slot + 1)
        .map_or(index.elements.len(), |next| next.element);
    (source.text.len() <= 1024 * 1024 && end.checked_sub(source.element)? <= 16_384).then_some(slot)
}

/// The producer reserves wire overhead and allows each distinct context to be
/// repeated in every bounded exchange of the source-ordered verifier.
pub(super) struct CaptureBudget {
    bytes: usize,
    contexts: HashMap<Arc<UnitContext>, (usize, usize)>,
}

impl Default for CaptureBudget {
    fn default() -> Self {
        Self {
            bytes: 512 * MAX_TEXT_EXCHANGES,
            contexts: HashMap::new(),
        }
    }
}

impl CaptureBudget {
    pub(super) fn charge_unit(&mut self, input: &UnitInput) -> Option<()> {
        if input.html.len() > MAX_DEMAND_BYTES {
            return None;
        }
        let text = serde_json::to_string(&input.html).ok()?.len() + 32;
        let (context, reserve) =
            if let Some((known, repetitions)) = self.contexts.get_mut(&input.context) {
                let reserve = if *repetitions < MAX_TEXT_EXCHANGES {
                    *repetitions += 1;
                    *known
                } else {
                    0
                };
                (*known, reserve)
            } else {
                let context = context_bytes(&input.context)?;
                self.contexts
                    .insert(Arc::clone(&input.context), (context, 1));
                (context, context)
            };
        if text + context > MAX_DEMAND_BYTES {
            return None;
        }
        self.charge(text + reserve)
    }

    pub(super) fn charge_strut(&mut self, context: &UnitContext) -> Option<()> {
        self.charge(context_bytes(context)?)
    }

    fn charge(&mut self, bytes: usize) -> Option<()> {
        self.bytes = self.bytes.checked_add(bytes)?;
        (self.bytes <= MAX_TEXT_BYTES).then_some(())
    }
}

fn context_bytes(context: &UnitContext) -> Option<usize> {
    let raw = context
        .ancestors
        .iter()
        .try_fold(context.closing.len(), |count, shell| {
            count.checked_add(shell.len() + 3)
        })?;
    if raw > MAX_DEMAND_BYTES {
        return None;
    }
    let bytes = serde_json::to_string(context).ok()?.len() + 16;
    (bytes <= MAX_DEMAND_BYTES).then_some(bytes)
}
