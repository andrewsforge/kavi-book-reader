//! Address a trusted EOF snapshot without replaying the source prefix. The
//! mutable-font branch first checks every numerical dependency of that trust.

mod verify;

use super::cache::Candidate;
use super::measure::Block;
use super::{Event, Layout, Origin};
use crate::pagination_cache::{
    snapshot::{block_witness, note_witness, residual::Witness, Recipe},
    Completed, Lookup, Measured,
};
use ebook_engine::linebreak::{blocks, Flow};
use ebook_engine::locator::pages::Catalogue;
use ebook_engine::paginate::Cursor;
use ebook_engine::source::Scope;
use std::collections::{BTreeMap, BTreeSet};
use tokio::sync::mpsc;

/// The one decision shared by the UI retry policy and native presentation owner.
pub(in crate::paginator_bridge::rust_layout) enum Admission {
    Direct(Snapshot),
    VerifyResidual {
        snapshot: Snapshot,
        witness: Witness,
    },
    Ordinary(Lookup<Completed>),
}

/// The common addressed result; the residual variant cannot adopt it before verification.
pub(in crate::paginator_bridge::rust_layout) struct Snapshot {
    pub(in crate::paginator_bridge::rust_layout) pages: Vec<ebook_engine::paginate::Page>,
    measured: Measured,
    recipe: Recipe,
}

impl Admission {
    pub(in crate::paginator_bridge::rust_layout) fn select(
        ordinary: Lookup<Completed>,
        residual: Lookup<Completed>,
        trusted: bool,
        book: &crate::book_loader::ReflowBook,
    ) -> Self {
        if trusted {
            let Lookup::Hit(record) = ordinary else {
                return Self::Ordinary(ordinary);
            };
            return match bind(record, book) {
                Some((snapshot, None)) => Self::Direct(snapshot),
                _ => Self::Ordinary(Lookup::Corrupt),
            };
        }
        if let Lookup::Hit(record) = residual {
            if let Some((snapshot, Some(witness))) = bind(record, book) {
                return Self::VerifyResidual { snapshot, witness };
            }
        }
        Self::Ordinary(ordinary)
    }
}

fn bind(
    record: Completed,
    book: &crate::book_loader::ReflowBook,
) -> Option<(Snapshot, Option<Witness>)> {
    let body = book
        .source
        .index
        .blocks
        .partition_point(|block| block.scope == Scope::Body);
    let recipe = record.recipe.filter(|recipe| {
        recipe.blocks.len() == body
            && recipe.notes.len() == book.doc.notes.len()
            && body.checked_add(recipe.notes.len()) == Some(book.source.index.blocks.len())
    })?;
    Some((
        Snapshot {
            pages: record.pages,
            measured: record.measured,
            recipe,
        },
        record.residual,
    ))
}

pub(super) struct Restored {
    recipe: Recipe,
    measured: Measured,
    // Indexed by the first global flow line, not by the order of navigation.
    origins: BTreeMap<usize, Vec<Origin>>,
    // Do not publish even navigation ranges until the requested spread is reconstructed.
    pub(super) staged: Option<Catalogue>,
    #[cfg(feature = "perf_metrics")]
    acknowledged: bool,
}

impl Layout<'_> {
    /// Finish any pending live verification before even staging catalogue ranges.
    pub(super) async fn begin(
        &mut self,
        admission: Admission,
        events: &mpsc::Sender<Event>,
    ) -> Result<(Candidate, Option<String>), String> {
        let snapshot = match admission {
            Admission::Ordinary(lookup) => return Ok((Candidate::new(lookup), None)),
            Admission::Direct(snapshot) => snapshot,
            Admission::VerifyResidual { snapshot, witness } => {
                #[cfg(feature = "perf_metrics")]
                let (started, units, struts, hosts) = (
                    std::time::Instant::now(),
                    witness.units.len(),
                    witness.struts.len(),
                    witness.hosts.len(),
                );
                let result = async {
                    self.verify_residual(
                        witness,
                        &snapshot.measured,
                        snapshot.recipe.footer,
                        events,
                    )
                    .await?;
                    let (reply, result) = tokio::sync::oneshot::channel();
                    events
                        .send(Event::ConfirmFaces(reply))
                        .await
                        .map_err(|_| "Layout owner closed")?;
                    if !result.await.map_err(|_| "Font proof cancelled")?
                        || !self
                            .seed
                            .as_ref()
                            .is_some_and(super::residual::Seed::served)
                    {
                        return Err("Snapshot faces are no longer bound".into());
                    }
                    Ok::<(), String>(())
                }
                .await;
                #[cfg(feature = "perf_metrics")]
                crate::perf_metrics::record(crate::perf_metrics::Event::LayoutResidual {
                    generation: self.request.generation,
                    outcome: if result.is_ok() { "agreed" } else { "rejected" },
                    duration_us: Some(started.elapsed().as_micros()),
                    units,
                    struts,
                    hosts,
                });
                result?;
                snapshot
            }
        };
        Ok(self.adopt(snapshot))
    }

    /// A complete, checksummed record is still bound to the currently parsed source.
    fn adopt(
        &mut self,
        Snapshot {
            pages,
            measured,
            recipe,
        }: Snapshot,
    ) -> (Candidate, Option<String>) {
        let mut catalogue = Catalogue::default();
        catalogue.extend(&pages, true);
        #[cfg(feature = "perf_metrics")]
        let contents_started = std::time::Instant::now();
        let updates = self.contents.advance(&pages, true, &catalogue);
        #[cfg(feature = "perf_metrics")]
        if !updates.is_empty() {
            crate::perf_metrics::record(crate::perf_metrics::Event::Contents {
                duration_us: contents_started.elapsed().as_secs_f64() * 1_000_000.0,
                entries: updates.len(),
            });
        }
        self.toc_updates.extend(updates);
        let signature = self
            .frame
            .key
            .as_ref()
            .map(|key| format!("{key}|{:x}", measured.identity()));
        self.cursor = Cursor::from_completed(self.frame.col_h, pages);
        self.eof = true;
        self.capture = None;
        self.restored = Some(Restored {
            recipe,
            measured,
            origins: BTreeMap::new(),
            staged: Some(catalogue),
            #[cfg(feature = "perf_metrics")]
            acknowledged: false,
        });
        (Candidate::new(Lookup::Unavailable), signature)
    }

    pub(super) fn origin(&self, line: usize) -> Option<Origin> {
        if let Some(record) = &self.restored {
            let (start, origins) = record.origins.range(..=line).next_back()?;
            return origins.get(line - start).copied();
        }
        self.origins.get(line).copied()
    }

    pub(super) async fn publish_snapshot_ranges(&mut self) {
        if let Some(catalogue) = self
            .restored
            .as_mut()
            .and_then(|record| record.staged.take())
        {
            *self.request.catalogue.write().await = catalogue;
        }
    }

    #[cfg(feature = "perf_metrics")]
    pub(super) fn observe_snapshot(&mut self) {
        if let Some(record) = self.restored.as_mut().filter(|record| !record.acknowledged) {
            record.acknowledged = true;
            crate::perf_metrics::record(crate::perf_metrics::Event::LayoutSnapshot {
                generation: self.request.generation,
                outcome: "restored",
                pages: self.cursor.pages().len(),
            });
            crate::perf_metrics::record(crate::perf_metrics::Event::LayoutOutcome {
                generation: self.request.generation,
                outcome: "published",
            });
        }
    }

    /// Use exactly the ordinary primitive and line generator for the selected blocks.
    /// No source prefix is scanned and no cached markup enters a `WebView`.
    pub(super) async fn reconstruct(
        &mut self,
        window: &[usize],
        events: &mpsc::Sender<Event>,
    ) -> Result<(), String> {
        let Some(restored) = &self.restored else {
            return Ok(());
        };
        let mut blocks = BTreeSet::new();
        let mut notes = BTreeSet::new();
        for &idx in window {
            let page = self
                .cursor
                .pages()
                .get(idx)
                .ok_or("Missing snapshot page")?;
            for block in restored.recipe.intersect(page.first_line, page.last_line) {
                let span = restored
                    .recipe
                    .span(block)
                    .ok_or("Missing snapshot block")?;
                if !span.is_empty() && !restored.origins.contains_key(&span.start) {
                    blocks.insert(u32::try_from(block).map_err(|error| error.to_string())?);
                }
            }
            for note in &page.notes {
                if !self
                    .flow
                    .note_layouts
                    .get(note.note as usize)
                    .is_some_and(Option::is_some)
                {
                    notes.insert(note.note);
                }
            }
        }
        if blocks.is_empty() && notes.is_empty() {
            return Ok(());
        }
        let mut batch = Vec::with_capacity(blocks.len() + notes.len());
        for (scope, block) in blocks
            .into_iter()
            .map(|b| (Scope::Body, b))
            .chain(notes.into_iter().map(|n| (Scope::Note(n), 0)))
        {
            batch.push(Block {
                prepared: blocks::prepare(
                    self.index,
                    &mut self.emitter,
                    scope,
                    block,
                    self.frame.col_w,
                )?,
                notes: Vec::new(),
            });
        }
        let image_start = self.images.len();
        let table_start = self.tables.len();
        self.measure(&mut batch, events).await?;
        self.verify_resources(image_start, table_start)?;
        for block in batch {
            match block.prepared.scope {
                Scope::Note(note) => {
                    let layout = self.note_layout(note, block.prepared)?;
                    let proof = self
                        .restored
                        .as_ref()
                        .and_then(|r| r.recipe.notes.get(note as usize))
                        .copied()
                        .flatten();
                    if proof != Some(note_witness(layout.lines())) {
                        return Err("Changed snapshot note".into());
                    }
                    self.flow.retain_note(layout);
                }
                Scope::Body => self.reconstruct_body(block)?,
            }
        }
        Ok(())
    }

    fn verify_resources(&self, image_start: usize, table_start: usize) -> Result<(), String> {
        let record = self.restored.as_ref().ok_or("Missing snapshot")?;
        if self.footer.map(f32::to_bits) != Some(record.recipe.footer) {
            return Err("Changed snapshot footer".into());
        }
        for row in &self.images[image_start..] {
            let key = (row.note, row.element);
            let same = record
                .measured
                .images
                .binary_search_by_key(&key, |row| (row.0, row.1))
                .ok()
                .and_then(|index| record.measured.images.get(index))
                .is_some_and(|stored| {
                    *stored == (row.note, row.element, row.width, row.above, row.below)
                });
            if !same {
                return Err("Changed snapshot image".into());
            }
        }
        for table in &self.tables[table_start..] {
            let geometry = &table.geometry;
            let same = record
                .measured
                .tables
                .binary_search_by_key(&(geometry.block, geometry.atom), |t| (t.0, t.1))
                .ok()
                .and_then(|index| record.measured.tables.get(index))
                == Some(&crate::pagination_cache::table_record(
                    geometry,
                    &self.note_ids,
                ));
            if !same {
                return Err("Changed snapshot table".into());
            }
        }
        Ok(())
    }

    fn reconstruct_body(&mut self, block: Block) -> Result<(), String> {
        let ordinal = block.prepared.ordinal as usize;
        // Recreate this block's local line provenance, never an allocator or an intervening block.
        let saved = std::mem::take(&mut self.flow);
        self.flow.footer_overhead = self.footer.unwrap_or_default();
        let built = self.append(vec![block]);
        let local: Flow = std::mem::replace(&mut self.flow, saved);
        let origins = std::mem::take(&mut self.origins);
        built?;
        let record = self.restored.as_mut().ok_or("Missing snapshot")?;
        let span = record.recipe.span(ordinal).ok_or("Missing snapshot span")?;
        if span.len() != origins.len()
            || record.recipe.blocks[ordinal].1 != block_witness(&local, 0, 0)
        {
            return Err("Changed snapshot body lines".into());
        }
        record.origins.insert(span.start, origins);
        Ok(())
    }
}
