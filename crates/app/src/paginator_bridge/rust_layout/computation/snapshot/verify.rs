//! Rebind and remeasure only the recorded residual before admitting a snapshot.

use super::super::measure::primitives::UNIT_BYTES;
use super::super::residual::{
    accepts_host_reply, fit_bits, host_source_supported, source_slot, HostBudget, MAX_TEXT_BYTES,
    MAX_TEXT_EXCHANGES,
};
use super::super::{Event, Layout};
use crate::pagination_cache::snapshot::residual::{
    strut_digest, unit_digest, BlockRef, Extent, Strut, Unit, UnitRef, Witness,
};
use crate::pagination_cache::Measured;
use ebook_engine::html::units::{UNIT_CLOSE, UNIT_OPEN};
use ebook_engine::metrics::units::UnitInput;
use ebook_engine::source::text::units::units;
use std::cmp::Ordering;
use tokio::sync::mpsc;

// The compact command sent by Channel::measure, with empty struts and a null batch.
const EMPTY_COMMAND_BYTES: usize =
    r#"{"op":"measure","struts":[],"batch":null,"capture":false}"#.len();
const UNIT_COMMAND_BYTES: usize = EMPTY_COMMAND_BYTES - "null".len();

#[derive(Default)]
struct TextBudget {
    bytes: usize,
    exchanges: usize,
}

impl TextBudget {
    fn room(&self) -> Result<usize, &'static str> {
        if self.exchanges == MAX_TEXT_EXCHANGES {
            return Err("Residual text exchange limit exceeded");
        }
        Ok(UNIT_BYTES.min(MAX_TEXT_BYTES - self.bytes))
    }

    fn charge(&mut self, bytes: usize) -> Result<(), &'static str> {
        if bytes > self.room()? {
            return Err("Residual text byte limit exceeded");
        }
        self.bytes += bytes;
        self.exchanges += 1;
        Ok(())
    }
}

impl Layout<'_> {
    /// Check a structurally validated witness against this source and measurement owner.
    /// Reuse only accepted live primitives on the subsequent reconstruction path.
    ///
    /// # Errors
    /// Rejects missing or changed inputs, unsupported hosts, measurement failures
    /// and exceeded budgets. On failure the caller must discard this layout owner.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(in super::super) async fn verify_residual(
        &mut self,
        witness: Witness,
        measured: &Measured,
        footer: u32,
        events: &mpsc::Sender<Event>,
    ) -> Result<(), String> {
        let Witness {
            units,
            struts,
            hosts,
            fits,
        } = witness;
        let mut budget = TextBudget::default();
        self.verify_residual_struts(&struts, footer, &mut budget, events)
            .await?;
        self.verify_residual_units(&units, footer, &mut budget, events)
            .await?;
        self.verify_residual_hosts(hosts, &fits, measured, events)
            .await
    }

    fn residual_block_index(&self, block: BlockRef) -> Result<usize, &'static str> {
        source_slot(self.index, block).ok_or("Unknown or oversized residual source block")
    }

    async fn rebind_residual_units(
        &mut self,
        recorded: &[Unit],
        events: &mpsc::Sender<Event>,
    ) -> Result<Vec<(UnitInput, Extent)>, String> {
        let mut bound = Vec::with_capacity(recorded.len());
        let mut bytes_left = MAX_TEXT_BYTES;
        for group in recorded
            .chunk_by(|Unit(UnitRef(left, ..), ..), Unit(UnitRef(right, ..), ..)| left == right)
        {
            tokio::task::consume_budget().await;
            if events.is_closed() {
                return Err("Layout owner closed".into());
            }
            let Unit(UnitRef(block, ..), ..) = &group[0];
            let slot = self.residual_block_index(*block)?;
            let mut source = units(self.index, slot)
                .ok_or("Cannot bind residual text block")?
                .into_iter();
            for Unit(origin, digest, extent) in group {
                tokio::task::consume_budget().await;
                let unit = loop {
                    if events.is_closed() {
                        return Err("Layout owner closed".into());
                    }
                    let unit = source.next().ok_or("Missing residual text unit")?;
                    match UnitRef::from(unit.source.start).cmp(origin) {
                        Ordering::Less => (),
                        Ordering::Equal => break unit,
                        Ordering::Greater => return Err("Missing residual text unit".into()),
                    }
                };
                let input = self
                    .emitter
                    .emit(&unit)?
                    .ok_or("Residual address is not measurable text")?;
                // The shared wrapper is not sent. Raw contents lower-bound the
                // wire bytes and keep the staging vector bounded before batching.
                let bytes = input
                    .html
                    .strip_prefix(UNIT_OPEN)
                    .and_then(|html| html.strip_suffix(UNIT_CLOSE))
                    .ok_or("Residual text unit without its wrapper")?
                    .len();
                let context_bytes = input.context.closing.len()
                    + input
                        .context
                        .ancestors
                        .iter()
                        .map(String::len)
                        .sum::<usize>();
                if bytes + context_bytes > UNIT_BYTES {
                    return Err("Residual text unit exceeds the batch byte limit".into());
                }
                bytes_left = bytes_left
                    .checked_sub(bytes)
                    .ok_or("Residual text byte limit exceeded")?;
                if unit_digest(&input) != *digest {
                    return Err("Changed residual text input".into());
                }
                bound.push((input, *extent));
            }
        }
        Ok(bound)
    }

    async fn verify_residual_units(
        &mut self,
        recorded: &[Unit],
        footer: u32,
        budget: &mut TextBudget,
        events: &mpsc::Sender<Event>,
    ) -> Result<(), String> {
        let mut bound = self
            .rebind_residual_units(recorded, events)
            .await?
            .into_iter();
        while !bound.as_slice().is_empty() {
            let inputs = bound.as_slice();
            let room = budget
                .room()?
                .checked_sub(UNIT_COMMAND_BYTES)
                .filter(|&bytes| bytes > 0)
                .ok_or("Residual text byte limit exceeded")?;
            let pending = self
                .metrics
                .request(inputs.iter().map(|(input, _)| input), usize::MAX, room)?
                .ok_or("Repeated residual text input")?;
            let count = pending.inputs.len();
            let expected = &inputs[..count];
            // The producer records first-seen inputs only; a skipped input in
            // this ordered slice is not evidence that its receipt matched.
            if !pending
                .inputs
                .iter()
                .eq(expected.iter().map(|(input, _)| input))
            {
                return Err("Repeated residual text input".into());
            }
            let batch = serde_json::to_value(pending).map_err(|error| error.to_string())?;
            budget.charge(UNIT_COMMAND_BYTES + batch.to_string().len())?;
            let reply = self
                .request_primitives(&[], Some(batch), false, events)
                .await?;
            let units = reply.units.ok_or("Missing residual text reply")?;
            if reply.footer.to_bits() != footer
                || !units
                    .extents
                    .iter()
                    .copied()
                    .map(Extent::from)
                    .eq(expected.iter().map(|(_, extent)| *extent))
            {
                return Err("Changed residual text or footer geometry".into());
            }
            self.metrics.accept(units)?;
            bound.by_ref().take(count).for_each(drop);
        }
        Ok(())
    }

    async fn verify_residual_struts(
        &mut self,
        recorded: &[Strut],
        footer: u32,
        budget: &mut TextBudget,
        events: &mpsc::Sender<Event>,
    ) -> Result<(), String> {
        let mut contexts = Vec::with_capacity(recorded.len());
        let mut sizes = Vec::with_capacity(recorded.len());
        for &Strut(block, element, digest, _) in recorded {
            tokio::task::consume_budget().await;
            if events.is_closed() {
                return Err("Layout owner closed".into());
            }
            let slot = self.residual_block_index(block)?;
            let root = self.index.blocks[slot].element;
            if !(root..self.index.subtree_end(root)).contains(&element) {
                return Err("Residual strut outside its source block".into());
            }
            let range = self
                .index
                .element_range(element)
                .ok_or("Unknown residual strut element")?;
            if BlockRef::new(range.start.scope, range.start.block) != block
                || BlockRef::new(range.end.scope, range.end.block) != block
            {
                return Err("Residual strut outside its source block".into());
            }
            let context = self.emitter.context(element, block.0.is_some())?;
            if strut_digest(&context) != digest || contexts.contains(&context) {
                return Err("Changed or repeated residual strut context".into());
            }
            let bytes = serde_json::to_string(context.as_ref())
                .map_err(|error| error.to_string())?
                .len();
            if bytes > UNIT_BYTES - EMPTY_COMMAND_BYTES {
                return Err("Residual strut exceeds the batch byte limit".into());
            }
            sizes.push(bytes);
            contexts.push(context);
        }
        let mut extents = Vec::with_capacity(contexts.len());
        let mut start = 0;
        loop {
            let room = budget.room()?;
            let mut bytes = EMPTY_COMMAND_BYTES;
            let mut end = start;
            while let Some(&size) = sizes.get(end) {
                let next = bytes + size + usize::from(end > start);
                if next > room {
                    break;
                }
                bytes = next;
                end += 1;
            }
            if end == start && start < contexts.len() {
                return Err("Residual strut exceeds the remaining text byte limit".into());
            }
            budget.charge(bytes)?;
            let reply = self
                .request_primitives(&contexts[start..end], None, false, events)
                .await?;
            if reply.units.is_some()
                || reply.footer.to_bits() != footer
                || !reply
                    .struts
                    .iter()
                    .copied()
                    .map(Extent::from)
                    .eq(recorded[start..end].iter().map(|strut| strut.3))
            {
                return Err("Changed residual strut or footer geometry".into());
            }
            extents.extend(reply.struts);
            if end == contexts.len() {
                // Even an empty strut list requires the live footer exchange.
                self.accept_struts(contexts, extents, reply.footer);
                return Ok(());
            }
            start = end;
        }
    }

    async fn verify_residual_hosts(
        &mut self,
        blocks: Vec<BlockRef>,
        fits: &[(usize, [u32; 2])],
        measured: &Measured,
        events: &mpsc::Sender<Event>,
    ) -> Result<(), String> {
        let mut hosts = Vec::with_capacity(blocks.len());
        let mut origins = Vec::with_capacity(measured.images.len());
        let mut budget = HostBudget::default();
        for &block in &blocks {
            tokio::task::consume_budget().await;
            if events.is_closed() {
                return Err("Layout owner closed".into());
            }
            if !host_source_supported(self.index, block) {
                return Err("Residual image source exceeds byte limit".into());
            }
            let host = self.host(block)?.ok_or("Missing residual image host")?;
            if budget.charge(&host).is_none()
                || host.images.len() > measured.images.len() - origins.len()
            {
                return Err("Unsupported residual image host".into());
            }
            origins.extend(host.images.iter().map(|image| (host.note, image.element)));
            hosts.push(host);
        }
        origins.sort_unstable();
        if !origins
            .into_iter()
            .eq(measured.images.iter().map(|row| (row.0, row.1)))
        {
            return Err("Changed residual image origins".into());
        }
        if hosts.is_empty() {
            return if fits.is_empty() {
                Ok(())
            } else {
                Err("Unexpected residual image fits".into())
            };
        }

        let mut hosted = self.request_hosts(hosts, events).await?;
        if !accepts_host_reply(measured.images.len(), &hosted) || hosted.fits.len() != fits.len() {
            return Err("Incomplete residual image measurement".into());
        }
        hosted
            .images
            .sort_unstable_by_key(|row| (row.note, row.element));
        let live = hosted.images.iter().map(|row| {
            (
                row.note,
                row.element,
                [row.width, row.above, row.below].map(f32::to_bits),
            )
        });
        let stored = measured
            .images
            .iter()
            .map(|&(note, element, width, above, below)| {
                (note, element, [width, above, below].map(f32::to_bits))
            });
        if !live.eq(stored) || fit_bits(hosted.fits.iter().copied()).as_slice() != fits {
            return Err("Changed residual image geometry".into());
        }
        self.accept_hosts(hosted)?;
        self.verified_hosts.extend(blocks);
        Ok(())
    }
}
