//! Exchange supplied hosts and text primitives on the single measurement channel.

use super::{paragraphs, Block};
use crate::pagination_cache::snapshot::residual::BlockRef;
use crate::paginator_bridge::rust_layout::computation::residual::{accepts_host_reply, Seed};
use crate::paginator_bridge::rust_layout::computation::{
    scope_code, Event, Hosted, Layout, Primitives,
};
use ebook_engine::html::{measurement, subtree::Resources};
use ebook_engine::linebreak::blocks::Prepared;
use ebook_engine::metrics::units::{UnitContext, UnitExtent};
use ebook_engine::source::Scope;
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::{mpsc, oneshot};

/// Encoded-byte budget of one complete-unit request.
pub(in super::super) const UNIT_BYTES: usize = 65_536;

fn valid(extent: UnitExtent) -> bool {
    [extent.advance, extent.ascent, extent.descent]
        .iter()
        .all(|value| value.is_finite() && *value >= 0.0)
}

fn prepared(block: &Block) -> impl Iterator<Item = &Prepared> {
    std::iter::once(&block.prepared).chain(block.notes.iter().map(|(_, note)| note))
}

impl Layout<'_> {
    pub(in super::super) async fn measure(
        &mut self,
        batch: &mut [Block],
        events: &mpsc::Sender<Event>,
    ) -> Result<(), String> {
        self.measure_objects(batch, events).await?;
        for block in batch.iter_mut() {
            let markers = match block.prepared.scope {
                Scope::Body => self.markers(block.prepared.ordinal)?,
                Scope::Note(_) => HashMap::new(),
            };
            self.bind(&mut block.prepared, &markers)?;
            for (_, prepared) in &mut block.notes {
                self.bind(prepared, &HashMap::new())?;
            }
        }
        let mut contexts: Vec<Arc<UnitContext>> = Vec::new();
        let mut strut_origins = Vec::new();
        for block in batch.iter().flat_map(prepared) {
            for para in &block.paragraphs {
                if !self.struts.contains_key(&para.context) && !contexts.contains(&para.context) {
                    contexts.push(Arc::clone(&para.context));
                    if self.seed.is_some() {
                        strut_origins
                            .push((BlockRef::new(block.scope, block.ordinal), para.element));
                    }
                }
            }
        }
        loop {
            let capture = self.seed.is_some();
            let pending = self.metrics.request(
                batch
                    .iter()
                    .flat_map(paragraphs)
                    .flat_map(|para| &para.entries)
                    .filter_map(|entry| entry.input.as_ref()),
                usize::MAX,
                UNIT_BYTES,
            )?;
            if pending.is_none() && contexts.is_empty() && self.footer.is_some() {
                return Ok(());
            }
            let origins = pending
                .filter(|_| capture)
                .and_then(|request| Seed::origins(batch, request));
            let request = pending
                .map(serde_json::to_value)
                .transpose()
                .map_err(|error| error.to_string())?;
            let asked = request.is_some();
            let struts = std::mem::take(&mut contexts);
            let primitives = self
                .request_primitives(&struts, request, capture, events)
                .await?;
            match (asked, primitives.units) {
                (true, Some(units)) => self.metrics.accept(units)?,
                (false, None) => (),
                _ => return Err("Mismatched complete-unit reply".into()),
            }
            if let Some(seed) = &mut self.seed {
                let complete = seed
                    .struts(
                        &strut_origins,
                        &struts,
                        &primitives.struts,
                        primitives.footer,
                        self.index,
                    )
                    .is_some()
                    && (!asked
                        || origins
                            .as_ref()
                            .zip(primitives.faces.as_deref())
                            .is_some_and(|(inputs, faces)| {
                                seed.units(inputs, faces, &self.metrics, self.index)
                                    .is_some()
                            }));
                if !complete {
                    self.discard_seed("incomplete_primitives");
                }
            }
            strut_origins.clear();
            self.accept_struts(struts, primitives.struts, primitives.footer);
            if !asked {
                return Ok(());
            }
        }
    }

    async fn measure_objects(
        &mut self,
        batch: &[Block],
        events: &mpsc::Sender<Event>,
    ) -> Result<(), String> {
        let hosts: Vec<_> = batch
            .iter()
            .flat_map(prepared)
            .filter(|block| block.hosted)
            .map(|block| BlockRef::new(block.scope, block.ordinal))
            .filter(|block| !self.verified_hosts.contains(block))
            .map(|block| self.host(block))
            .filter_map(Result::transpose)
            .collect::<Result<_, _>>()?;
        if hosts.is_empty() {
            return Ok(());
        }
        let expected = self
            .seed
            .as_mut()
            .and_then(|seed| seed.hosts(&hosts, self.index));
        let hosted = self.request_hosts(hosts, events).await?;
        if expected.is_some_and(|count| !accepts_host_reply(count, &hosted))
            || (self.seed.is_some() && expected.is_none())
        {
            self.discard_seed("unsupported_host");
        }
        self.accept_hosts(hosted)
    }

    /// Supply the existing image/table projection of this source block.
    pub(in super::super) fn host(
        &self,
        block: BlockRef,
    ) -> Result<Option<measurement::Host>, String> {
        let resources = Resources {
            url: &|href| self.request.reflow.resources.url(href),
            fit: &|_| None,
        };
        Ok(measurement::host(
            &self.request.reflow.source,
            block.scope(),
            block.1,
            &resources,
        )?)
    }

    pub(in super::super) async fn request_hosts(
        &self,
        hosts: Vec<measurement::Host>,
        events: &mpsc::Sender<Event>,
    ) -> Result<Hosted, String> {
        let (reply, receiver) = oneshot::channel();
        events
            .send(Event::Hosts { hosts, reply })
            .await
            .map_err(|_| "Layout owner closed")?;
        receiver.await.map_err(|_| "Host measurement cancelled")?
    }

    pub(in super::super) async fn request_primitives(
        &mut self,
        struts: &[Arc<UnitContext>],
        batch: Option<serde_json::Value>,
        capture: bool,
        events: &mpsc::Sender<Event>,
    ) -> Result<Primitives, String> {
        self.requests += 1;
        self.bytes += batch.as_ref().map_or(0, |value| value.to_string().len());
        let (reply, receiver) = oneshot::channel();
        events
            .send(Event::Measure {
                struts: struts.to_vec(),
                batch,
                capture,
                reply,
            })
            .await
            .map_err(|_| "Layout owner closed")?;
        let primitives = receiver.await.map_err(|_| "Measurement cancelled")??;
        if primitives.struts.len() != struts.len()
            || primitives
                .struts
                .iter()
                .any(|strut| !valid(*strut) || strut.ascent + strut.descent <= 0.0)
            || !primitives.footer.is_finite()
            || primitives.footer < 0.0
        {
            return Err("Invalid paragraph strut reply".into());
        }
        Ok(primitives)
    }

    pub(in super::super) fn accept_struts(
        &mut self,
        contexts: Vec<Arc<UnitContext>>,
        extents: Vec<UnitExtent>,
        footer: f32,
    ) {
        self.struts.extend(contexts.into_iter().zip(extents));
        self.footer = Some(footer);
        self.flow.footer_overhead = footer;
    }

    pub(in super::super) fn accept_hosts(&mut self, hosted: Hosted) -> Result<(), String> {
        if !hosted.images_ready {
            self.capture = None;
            if self.restored.is_some() {
                return Err("Unresolved snapshot image".into());
            }
        }
        for row in &hosted.images {
            let extent = UnitExtent {
                advance: row.width,
                ascent: row.above,
                descent: row.below,
            };
            if !valid(extent) {
                return Err("Invalid image measurement".into());
            }
            let range = self
                .index
                .element_range(row.element)
                .ok_or("Unknown measured image")?;
            let scope = row.note.map_or(Scope::Body, Scope::Note);
            if range.start.scope != scope {
                return Err("Image measurement outside its scope".into());
            }
            self.objects.insert(
                (scope_code(scope), range.start.block, range.start.atom),
                extent,
            );
        }
        self.images.extend(hosted.images);
        self.fits.extend(hosted.fits);
        for table in hosted.tables {
            if !table.geometry.is_valid() {
                return Err("Invalid table measurement".into());
            }
            self.table_of.insert(table.grid.element, self.tables.len());
            self.tables.push(table);
        }
        Ok(())
    }
}
