//! One bounded batch of the calculation: encountered body blocks and the notes
//! they reference first are prepared, their supplied hosts, new paragraph
//! struts and missing complete units are measured, their lines are generated
//! and appended to the flow, and the single page cursor advances.

use super::{scope_code, Event, Hosted, Layout, Origin, Primitives};
use crate::reflow_resources::tables::Resolved;
use ebook_engine::dom::LinkKind;
use ebook_engine::html::measurement;
use ebook_engine::html::subtree::Resources;
use ebook_engine::linebreak::blocks::{self, Item, Para, Prepared};
use ebook_engine::linebreak::cursor::text::{Entry, Paragraph, Step};
use ebook_engine::linebreak::line::Line;
use ebook_engine::linebreak::notes::NoteLayout;
use ebook_engine::linebreak::{AVOID_INSIDE, BREAK_AFTER, BREAK_BEFORE};
use ebook_engine::metrics::units::{UnitContext, UnitExtent};
use ebook_engine::paginate::PageState;
use ebook_engine::source::text::units::UnitKind;
use ebook_engine::source::{AtomKind, Scope};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::{mpsc, oneshot};

/// Encoded-byte budget of one complete-unit request.
const UNIT_BYTES: usize = 65_536;

/// One encountered body block and the notes it references first.
pub(super) struct Block {
    prepared: Prepared,
    notes: Vec<(u32, Prepared)>,
}

fn valid(extent: UnitExtent) -> bool {
    [extent.advance, extent.ascent, extent.descent]
        .iter()
        .all(|value| value.is_finite() && *value >= 0.0)
}

const ZERO: UnitExtent = UnitExtent {
    advance: 0.0,
    ascent: 0.0,
    descent: 0.0,
};

impl Layout<'_> {
    /// Prepare, measure, lay out and allocate the next bounded batch.
    pub(super) async fn step(
        &mut self,
        budget: usize,
        events: &mpsc::Sender<Event>,
    ) -> Result<(), String> {
        let mut batch = self.prepare(budget)?;
        self.measure(&mut batch, events).await?;
        self.append(batch)?;
        let eof = self.next >= self.body;
        self.cursor
            .advance(&self.flow, eof, || events.is_closed())
            .map_err(|stop| stop.to_string())?;
        if eof {
            if self.cursor.pages().is_empty()
                || !matches!(self.cursor.page(self.cursor.pages().len()), PageState::End)
            {
                return Err("Native layout did not reach verified EOF".into());
            }
            self.eof = true;
        }
        Ok(())
    }

    /// Note references of one body block by atom: `(atom, note)` in source order.
    pub(super) fn markers(&self, ordinal: u32) -> Result<HashMap<u32, u32>, String> {
        let block = self
            .index
            .block_index(Scope::Body, ordinal)
            .ok_or("Unknown body block")?;
        let root = self.index.blocks[block].element;
        let end = self.index.subtree_end(root);
        let links = &self.index.links;
        let first = links.partition_point(|link| link.element < root);
        let mut markers = HashMap::new();
        for link in links[first..].iter().take_while(|link| link.element < end) {
            if link.kind != LinkKind::Note {
                continue;
            }
            let Some(range) = self.index.element_range(link.element) else {
                continue;
            };
            let note = self
                .index
                .target(link.href.trim_start_matches('#'))
                .and_then(|target| match target.start.scope {
                    Scope::Note(note) => Some(note),
                    Scope::Body => None,
                });
            if let (Some(note), Scope::Body) = (note, range.start.scope) {
                markers.entry(range.start.atom).or_insert(note);
            }
        }
        Ok(markers)
    }

    fn prepare(&mut self, budget: usize) -> Result<Vec<Block>, String> {
        let mut batch = Vec::new();
        let mut used = 0;
        while self.next < self.body && (batch.is_empty() || used < budget) {
            let ordinal = self.next;
            let prepared = blocks::prepare(
                self.index,
                &mut self.emitter,
                Scope::Body,
                ordinal,
                self.frame.col_w,
            )?;
            let markers = self.markers(ordinal)?;
            let mut referenced: Vec<(u32, u32)> =
                markers.iter().map(|(atom, note)| (*atom, *note)).collect();
            referenced.sort_unstable();
            let mut notes = Vec::new();
            for (_, note) in referenced {
                let seen = self
                    .notes_seen
                    .get_mut(note as usize)
                    .ok_or("Unknown referenced note")?;
                if *seen {
                    continue;
                }
                *seen = true;
                let note_block = blocks::prepare(
                    self.index,
                    &mut self.emitter,
                    Scope::Note(note),
                    0,
                    self.frame.col_w,
                )?;
                used += units(&note_block);
                notes.push((note, note_block));
            }
            used += units(&prepared).max(1);
            batch.push(Block { prepared, notes });
            self.next += 1;
        }
        Ok(batch)
    }

    async fn measure(
        &mut self,
        batch: &mut [Block],
        events: &mpsc::Sender<Event>,
    ) -> Result<(), String> {
        let hosts = self.hosts(batch)?;
        if !hosts.is_empty() {
            let (reply, receiver) = oneshot::channel();
            events
                .send(Event::Hosts { hosts, reply })
                .await
                .map_err(|_| "Layout owner closed")?;
            let hosted = receiver.await.map_err(|_| "Host measurement cancelled")??;
            self.accept_hosts(hosted)?;
        }
        for block in batch.iter_mut() {
            let markers = self.markers(block.prepared.ordinal)?;
            self.bind(&mut block.prepared, &markers)?;
            for (_, prepared) in &mut block.notes {
                self.bind(prepared, &HashMap::new())?;
            }
        }
        let mut contexts: Vec<Arc<UnitContext>> = Vec::new();
        for para in batch.iter().flat_map(paragraphs) {
            if !self.struts.contains_key(&para.context) && !contexts.contains(&para.context) {
                contexts.push(Arc::clone(&para.context));
            }
        }
        loop {
            let request = self
                .metrics
                .request(
                    batch
                        .iter()
                        .flat_map(paragraphs)
                        .flat_map(|para| &para.entries)
                        .filter_map(|entry| entry.input.as_ref()),
                    usize::MAX,
                    UNIT_BYTES,
                )?
                .map(serde_json::to_value)
                .transpose()
                .map_err(|e| e.to_string())?;
            if request.is_none() && contexts.is_empty() && self.footer.is_some() {
                return Ok(());
            }
            let asked = request.is_some();
            let struts = std::mem::take(&mut contexts);
            self.requests += 1;
            self.bytes += request.as_ref().map_or(0, |value| value.to_string().len());
            let (reply, receiver) = oneshot::channel();
            events
                .send(Event::Measure {
                    struts: struts.clone(),
                    batch: request,
                    reply,
                })
                .await
                .map_err(|_| "Layout owner closed")?;
            let primitives: Primitives = receiver.await.map_err(|_| "Measurement cancelled")??;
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
            self.struts
                .extend(struts.into_iter().zip(primitives.struts));
            self.footer = Some(primitives.footer);
            self.flow.footer_overhead = primitives.footer;
            match (asked, primitives.units) {
                (true, Some(units)) => self.metrics.accept(units)?,
                (false, None) => return Ok(()),
                _ => return Err("Mismatched complete-unit reply".into()),
            }
        }
    }

    /// Supplied hosts of the batch's image- or table-bearing blocks and notes.
    fn hosts(&self, batch: &[Block]) -> Result<Vec<ebook_engine::html::measurement::Host>, String> {
        let resources = Resources {
            url: &|href| self.request.reflow.resources.url(href),
            fit: &|_| None,
        };
        let mut hosts = Vec::new();
        for block in batch {
            if block.prepared.hosted {
                hosts.extend(measurement::host(
                    &self.request.reflow.source,
                    Scope::Body,
                    block.prepared.ordinal,
                    &resources,
                )?);
            }
            for (note, prepared) in &block.notes {
                if prepared.hosted {
                    hosts.extend(measurement::host(
                        &self.request.reflow.source,
                        Scope::Note(*note),
                        0,
                        &resources,
                    )?);
                }
            }
        }
        Ok(hosts)
    }

    fn accept_hosts(&mut self, hosted: Hosted) -> Result<(), String> {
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

    /// Bind object extents and body note references to the prepared units.
    pub(super) fn bind(
        &self,
        prepared: &mut Prepared,
        markers: &HashMap<u32, u32>,
    ) -> Result<(), String> {
        let block = self
            .index
            .block_index(prepared.scope, prepared.ordinal)
            .ok_or("Unknown prepared block")?;
        let atoms = self.index.atoms(block).ok_or("Unknown prepared block")?;
        let marker = match prepared.scope {
            Scope::Note(_) => {
                let root = self.index.blocks[block].element;
                self.index
                    .elements
                    .get(root + 1)
                    .filter(|element| {
                        element.parent == Some(root)
                            && element.tag == "sup"
                            && element.classes == "note-num"
                    })
                    .and_then(|_| self.index.element_range(root + 1))
            }
            Scope::Body => None,
        };
        let scope = scope_code(prepared.scope);
        for entry in prepared
            .paragraphs
            .iter_mut()
            .flat_map(|para| &mut para.entries)
        {
            let start = entry.unit.source.start;
            if matches!(entry.unit.kind, UnitKind::Marker | UnitKind::Object) {
                entry.note = markers.get(&start.atom).copied();
            }
            if entry.unit.kind != UnitKind::Object {
                continue;
            }
            let atom = atoms
                .get(start.atom as usize)
                .ok_or("Unknown object atom")?;
            entry.object = Some(if atom.kind == AtomKind::Terminal && atom.text.is_empty() {
                ZERO
            } else if marker.is_some_and(|marker| {
                marker.start <= entry.unit.source.start && entry.unit.source.end <= marker.end
            }) {
                // Note-marker images keep zero extent, as in the note probe.
                ZERO
            } else {
                *self
                    .objects
                    .get(&(scope, start.block, start.atom))
                    .ok_or("Missing inline image measurement")?
            });
        }
        Ok(())
    }

    /// Generate one paragraph's lines with its measured strut.
    pub(super) fn generate(&self, para: Para) -> Result<(Vec<Line>, Vec<Entry>), String> {
        let strut = *self
            .struts
            .get(&para.context)
            .ok_or("Missing paragraph strut")?;
        let layout = para.layout(strut);
        let mut generator = Paragraph::new(para.entries, layout)?;
        let mut lines = Vec::new();
        loop {
            match generator.advance(&self.metrics, false)? {
                Step::Progress => {}
                Step::Line(line) => lines.push(line),
                Step::Done => break,
                Step::NeedMetrics => return Err("Missing complete-unit metrics".into()),
                Step::Cancelled => return Err("Paragraph generation cancelled".into()),
            }
        }
        Ok((lines, generator.into_entries()))
    }

    /// One note's retained layout; an empty note keeps one strut-high line and
    /// its final spacing.
    pub(super) fn note_layout(&self, note: u32, prepared: Prepared) -> Result<NoteLayout, String> {
        let para = prepared
            .paragraphs
            .into_iter()
            .next()
            .ok_or("Note without its paragraph")?;
        let strut = *self.struts.get(&para.context).ok_or("Missing note strut")?;
        let layout = para.layout(strut);
        let source = self
            .index
            .element_range(para.element)
            .ok_or("Unknown note element")?;
        let (mut lines, _) = self.generate(para)?;
        if lines.is_empty() {
            lines.push(Line {
                source,
                runs: Vec::new(),
                notes: Vec::new(),
                advance: 0.0,
                offset: layout.indent,
                ascent: Some(strut.ascent),
                descent: Some(strut.descent),
                height: strut.ascent + strut.descent,
                before: layout.before,
                after: layout.after,
                final_line: true,
                explicit_break: false,
            });
        }
        NoteLayout::from_lines(note, lines).map_err(|e| e.to_string())
    }

    fn atom_of(&self, element: usize) -> Result<u32, String> {
        Ok(self
            .index
            .element_range(element)
            .ok_or("Unknown block element")?
            .start
            .atom)
    }

    fn append(&mut self, batch: Vec<Block>) -> Result<(), String> {
        for block in batch {
            for (note, prepared) in block.notes {
                let layout = self.note_layout(note, prepared)?;
                self.flow.retain_note(layout);
            }
            let Prepared {
                ordinal,
                items,
                paragraphs,
                breaks,
                ..
            } = block.prepared;
            let mut paragraphs: Vec<Option<Para>> = paragraphs.into_iter().map(Some).collect();
            let mut ranges = Vec::with_capacity(items.len());
            for item in items {
                let first = self.flow.lines.len();
                match item {
                    Item::Text(index) => {
                        let para = paragraphs
                            .get_mut(index)
                            .and_then(Option::take)
                            .ok_or("Unknown paragraph item")?;
                        let (lines, _) = self.generate(para)?;
                        for (line, record) in lines.iter().enumerate() {
                            self.flow.push_line(record)?;
                            self.origins.push(Origin::Line {
                                block: ordinal,
                                paragraph: u32::try_from(index).map_err(|e| e.to_string())?,
                                line: u32::try_from(line).map_err(|e| e.to_string())?,
                            });
                        }
                    }
                    Item::Object(element) => {
                        let atom = self.atom_of(element)?;
                        let extent = self
                            .objects
                            .get(&(0, ordinal, atom))
                            .ok_or("Missing block image measurement")?;
                        self.flow
                            .push_object(ordinal, atom, extent.ascent + extent.descent)?;
                        self.origins.push(Origin::Object(element));
                    }
                    Item::Leaf(element, height) => {
                        let atom = self.atom_of(element)?;
                        self.flow.push_leaf(ordinal, atom, height)?;
                        self.origins.push(Origin::Leaf(element));
                    }
                    Item::Table(element) => {
                        let model = *self
                            .table_of
                            .get(&element)
                            .ok_or("Missing table measurement")?;
                        let Resolved { geometry, .. } = &self.tables[model];
                        let note_ids = &self.note_ids;
                        self.flow
                            .push_table(geometry, |id| note_ids.get(id).copied())?;
                        for part in 0..self.flow.lines.len() - first {
                            self.origins.push(Origin::Table {
                                model: u32::try_from(model).map_err(|e| e.to_string())?,
                                part: u32::try_from(part).map_err(|e| e.to_string())?,
                            });
                        }
                    }
                }
                ranges.push((first, self.flow.lines.len()));
            }
            for entry in breaks {
                let (Some(&(first, _)), Some(&(_, last))) =
                    (ranges.get(entry.first), ranges.get(entry.last))
                else {
                    continue;
                };
                if first >= last {
                    continue;
                }
                if entry.flags & BREAK_BEFORE != 0 {
                    self.flow.lines[first].flags |= BREAK_BEFORE;
                }
                if entry.flags & BREAK_AFTER != 0 {
                    self.flow.lines[last - 1].flags |= BREAK_AFTER;
                }
                if entry.flags & AVOID_INSIDE != 0 {
                    for line in &mut self.flow.lines[first..last] {
                        line.flags |= AVOID_INSIDE;
                    }
                }
            }
            self.flow.blocks = self.flow.blocks.max(ordinal + 1);
        }
        Ok(())
    }
}

fn paragraphs(block: &Block) -> impl Iterator<Item = &Para> {
    block
        .prepared
        .paragraphs
        .iter()
        .chain(block.notes.iter().flat_map(|(_, note)| &note.paragraphs))
}

fn units(prepared: &Prepared) -> usize {
    prepared
        .paragraphs
        .iter()
        .map(|para| para.entries.len())
        .sum()
}
