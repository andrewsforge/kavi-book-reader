//! Collect first-seen numerical witnesses from the ordinary measurement owner.

mod hosts;
mod text;

pub(super) use hosts::{supported_source as host_source_supported, HostBudget};
pub(super) use text::{source_slot, MAX_TEXT_BYTES, MAX_TEXT_EXCHANGES};

use super::measure::Block;
use super::{Hosted, Layout};
use crate::fonts::proof::Proof;
use crate::pagination_cache::snapshot::residual::{
    strut_digest, unit_digest, BlockRef, Strut, Unit, UnitRef, Witness, MAX_HOSTS, MAX_IMAGES,
    MAX_STRUTS, MAX_UNITS,
};
use crate::pagination_cache::Measured;
use ebook_engine::html::measurement::Host;
use ebook_engine::metrics::units::{UnitBatch, UnitContext, UnitExtent, UnitInput, UnitMetrics};
use ebook_engine::source::SourceIndex;
use std::collections::HashMap;
use std::sync::Arc;

pub(super) struct Seed {
    proof: Proof,
    witness: Witness,
    units: usize,
    footer: Option<u32>,
    host_budget: HostBudget,
    text_budget: text::CaptureBudget,
}

impl Seed {
    pub(super) fn new(proof: Proof) -> Self {
        Self {
            proof,
            witness: Witness::default(),
            units: 0,
            footer: None,
            host_budget: HostBudget::default(),
            text_budget: text::CaptureBudget::default(),
        }
    }

    pub(super) fn served(&self) -> bool {
        self.proof.served()
    }

    /// Associate the ordered request with its first occurrences, without cloning HTML.
    pub(super) fn origins<'a>(
        blocks: &'a [Block],
        request: &UnitBatch,
    ) -> Option<Vec<(&'a UnitInput, UnitRef)>> {
        let mut entries = blocks
            .iter()
            .flat_map(super::measure::paragraphs)
            .flat_map(|para| &para.entries);
        request
            .inputs
            .iter()
            .map(|input| {
                let entry = entries.find(|entry| entry.input.as_ref() == Some(input))?;
                Some((entry.input.as_ref()?, entry.unit.source.start.into()))
            })
            .collect()
    }

    pub(super) fn units(
        &mut self,
        inputs: &[(&UnitInput, UnitRef)],
        faces: &[Option<u16>],
        metrics: &UnitMetrics,
        index: &SourceIndex,
    ) -> Option<()> {
        if inputs.len() != faces.len() {
            return None;
        }
        self.units = self.units.checked_add(inputs.len())?;
        for (&(input, origin), &face) in inputs.iter().zip(faces) {
            if face.is_some_and(|face| self.proof.covers(face, input)) {
                continue;
            }
            if self.witness.units.len() == MAX_UNITS {
                return None;
            }
            source_slot(index, origin.0)?;
            self.text_budget.charge_unit(input)?;
            self.witness
                .units
                .push(Unit(origin, unit_digest(input), metrics.get(input)?.into()));
        }
        Some(())
    }

    pub(super) fn struts(
        &mut self,
        origins: &[(BlockRef, usize)],
        contexts: &[Arc<UnitContext>],
        extents: &[UnitExtent],
        footer: f32,
        index: &SourceIndex,
    ) -> Option<()> {
        let bits = footer.to_bits();
        if self.footer.replace(bits).is_some_and(|old| old != bits)
            || self.witness.struts.len() + origins.len() > MAX_STRUTS
            || origins.len() != contexts.len()
            || contexts.len() != extents.len()
        {
            return None;
        }
        for ((&(block, element), context), &extent) in origins.iter().zip(contexts).zip(extents) {
            source_slot(index, block)?;
            self.text_budget.charge_strut(context)?;
            self.witness
                .struts
                .push(Strut(block, element, strut_digest(context), extent.into()));
        }
        Some(())
    }

    pub(super) fn hosts(&mut self, hosts: &[Host], index: &SourceIndex) -> Option<usize> {
        if self.witness.hosts.len() + hosts.len() > MAX_HOSTS {
            return None;
        }
        let count = hosts.iter().try_fold(0, |count, host| {
            if !host_source_supported(index, BlockRef(host.note, host.block)) {
                return None;
            }
            Some(count + self.host_budget.charge(host)?)
        })?;
        self.witness
            .hosts
            .extend(hosts.iter().map(|host| BlockRef(host.note, host.block)));
        Some(count)
    }

    pub(super) fn finish(
        mut self,
        measured: &Measured,
        struts: usize,
        fits: &HashMap<usize, [f32; 2]>,
    ) -> Option<Witness> {
        if !self.served()
            || self.units != measured.units
            || self.witness.struts.len() != struts
            || fits.len() > MAX_IMAGES
        {
            return None;
        }
        self.witness.units.sort_unstable_by_key(|unit| unit.0);
        self.witness.struts.sort_unstable_by_key(|strut| strut.1);
        self.witness.hosts.sort_unstable();
        self.witness.fits = fit_bits(fits.iter().map(|(&element, &size)| (element, size)));
        self.witness.valid(measured).then_some(self.witness)
    }
}

impl Layout<'_> {
    pub(super) fn discard_seed(&mut self, reason: &'static str) {
        #[cfg(not(feature = "perf_metrics"))]
        let _ = reason;
        #[cfg(feature = "perf_metrics")]
        if let Some(seed) = &self.seed {
            crate::perf_metrics::record(crate::perf_metrics::Event::LayoutResidual {
                generation: self.request.generation,
                outcome: reason,
                duration_us: None,
                units: seed.witness.units.len(),
                struts: seed.witness.struts.len(),
                hosts: seed.witness.hosts.len(),
            });
        }
        self.seed = None;
        if !self.frame.trusted {
            self.capture = None;
        }
    }
}

pub(super) fn fit_bits(
    fits: impl IntoIterator<Item = (usize, [f32; 2])>,
) -> Vec<(usize, [u32; 2])> {
    let mut result: Vec<_> = fits
        .into_iter()
        .map(|(element, size)| (element, size.map(f32::to_bits)))
        .collect();
    result.sort_unstable_by_key(|fit| fit.0);
    result
}

/// Refuse incomplete or table-dependent receipts even when ordinary rendering can proceed.
pub(super) const fn accepts_host_reply(expected: usize, hosted: &Hosted) -> bool {
    hosted.images_ready && hosted.tables.is_empty() && hosted.images.len() == expected
}
