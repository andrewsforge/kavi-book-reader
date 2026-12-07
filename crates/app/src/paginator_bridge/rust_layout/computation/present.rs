//! Presentation of finalized pages: the bounded window of ready page HTML around
//! the requested spread and the incremental page catalogue.
//!
//! Pages are composed from the source on demand: the blocks shown by a page are
//! prepared and generated again with the same accepted measurements, so no
//! whole-book line or unit storage is retained. Source maps are sent with
//! atom-relative UTF-16 offsets; adjacent one-to-one intervals are merged.

use super::{scope_code, Event, Layout, Origin};
use crate::reflow_resources::tables::Resolved;
use ebook_engine::html::page::{Body, Composer, Footer, Kind, Lines, MapEntry, TablePart};
use ebook_engine::html::subtree::Resources;
use ebook_engine::linebreak::blocks;
use ebook_engine::linebreak::cursor::text::Entry;
use ebook_engine::linebreak::line::Line;
use ebook_engine::paginate::{Content, Page, PageState};
use ebook_engine::source::{Address, Scope, SourceIndex};
use serde_json::{json, Value};
use std::collections::HashMap;
use tokio::sync::{mpsc, oneshot};

type Regenerated = Vec<(usize, Vec<Line>, Vec<Entry>)>;
type Texts = HashMap<u32, Regenerated>;
type NoteEntries = HashMap<u32, (usize, Vec<Entry>)>;

/// `[atom, UTF-16 offset]` of an address inside its atom's original text.
fn utf16(index: &SourceIndex, address: Address) -> Option<[u32; 2]> {
    let block = index.block_index(address.scope, address.block)?;
    let atoms = index.atoms(block)?;
    let Some(atom) = atoms.get(address.atom as usize) else {
        return Some([address.atom, 0]);
    };
    let text = index.text.get(atom.text.clone())?;
    let byte = address.byte.min(text.len());
    let units = text.get(..byte)?.encode_utf16().count();
    Some([address.atom, u32::try_from(units).ok()?])
}

const fn code(kind: Kind) -> u8 {
    match kind {
        Kind::Text => 0,
        Kind::Space => 1,
        Kind::Hidden => 2,
        Kind::Marker => 3,
        Kind::Object => 4,
        Kind::Break => 5,
        Kind::Decoration => 6,
    }
}

/// Whether each rendered UTF-16 unit of the entry is one source unit.
fn one_to_one(index: &SourceIndex, entry: &MapEntry) -> bool {
    match entry.kind {
        Kind::Text | Kind::Marker => true,
        Kind::Space => {
            entry.local.1 - entry.local.0 == 1
                && index
                    .text_offset(entry.source.end)
                    .zip(index.text_offset(entry.source.start))
                    .is_some_and(|(end, start)| end.saturating_sub(start) == 1)
        }
        _ => false,
    }
}

/// Compact page-owner map: `[scope, block, atom, unit, end block, end atom,
/// end unit, from, to, kind, note, occurrence]`. Merged intervals stay inside
/// one source block, whose text the search corpus addresses separately.
fn js_map(index: &SourceIndex, map: &[MapEntry]) -> Result<Vec<Value>, String> {
    let mut merged: Vec<(MapEntry, u8)> = Vec::with_capacity(map.len());
    for entry in map {
        if let Some((last, kind)) = merged.last_mut() {
            if *kind == 0
                && one_to_one(index, entry)
                && last.note == entry.note
                && last.source.start.scope == entry.source.start.scope
                && last.source.start.block == entry.source.start.block
                && entry.source.end.block == entry.source.start.block
                && last.local.1 == entry.local.0
                && index.text_offset(last.source.end) == index.text_offset(entry.source.start)
            {
                last.source.end = entry.source.end;
                last.local.1 = entry.local.1;
                continue;
            }
        }
        let kind = if one_to_one(index, entry) {
            0
        } else {
            code(entry.kind)
        };
        merged.push((*entry, kind));
    }
    merged
        .into_iter()
        .map(|(entry, kind)| {
            let start = utf16(index, entry.source.start).ok_or("Unmapped page source")?;
            let end = utf16(index, entry.source.end).ok_or("Unmapped page source")?;
            Ok(json!([
                scope_code(entry.source.start.scope),
                entry.source.start.block,
                start[0],
                start[1],
                entry.source.end.block,
                end[0],
                end[1],
                entry.local.0,
                entry.local.1,
                kind,
                entry.note.map(|(note, _)| note),
                entry.note.map(|(_, occurrence)| occurrence)
            ]))
        })
        .collect()
}

impl Layout<'_> {
    /// Reject only the unresolved request, without invalidating the visible book.
    pub(super) async fn reject(
        &mut self,
        seq: u64,
        events: &mpsc::Sender<Event>,
    ) -> Result<(), String> {
        // A pre-ready rejected link must not consume/publish a staged total or TOC.
        let catalogue = if self
            .restored
            .as_ref()
            .is_some_and(|record| record.staged.is_some())
        {
            Value::Null
        } else {
            self.catalogue(None)
        };
        let packet = json!({"catalogue":catalogue,"window":[],"present":null,"rejected":seq});
        let (reply, receiver) = oneshot::channel();
        events
            .send(Event::Pages {
                packet,
                present: false,
                reply,
            })
            .await
            .map_err(|_| "Layout owner closed")?;
        receiver.await.map_err(|_| "Publication cancelled")??;
        Ok(())
    }

    /// Send the window around `page` and, unless the owner already applied it,
    /// present its spread for request `seq` and wait for the applied page and header.
    pub(super) async fn present(
        &mut self,
        page: usize,
        applied: bool,
        seq: u64,
        signature: Option<&str>,
        events: &mpsc::Sender<Event>,
    ) -> Result<(), String> {
        let spread = page - page % self.columns;
        let first = spread.saturating_sub(self.columns);
        let last = spread + 2 * self.columns;
        // A presented spread is sent alone; its neighbours follow at once.
        let (from, to) = if applied {
            (first, last)
        } else {
            (spread, spread + self.columns)
        };
        let window: Vec<usize> = (from..to)
            .filter(|index| matches!(self.cursor.page(*index), PageState::Ready(_)))
            .collect();
        if let Err(error) = self.reconstruct(&window, events).await {
            events
                .send(Event::RejectSnapshot)
                .await
                .map_err(|_| "Layout owner closed")?;
            return Err(error);
        }
        self.sent.retain(|index| (first..last).contains(index));
        let mut pages = Vec::new();
        for index in &window {
            if self.sent.insert(*index) {
                match self.compose(*index) {
                    Ok(page) => pages.push(page),
                    Err(error) => {
                        if self.restored.is_some() {
                            events
                                .send(Event::RejectSnapshot)
                                .await
                                .map_err(|_| "Layout owner closed")?;
                        }
                        return Err(error);
                    }
                }
            }
        }
        let packet = json!({"catalogue": self.catalogue(signature), "window": pages,
            "present": (!applied).then_some(spread), "seq": seq, "keep": [first, last], "snapshot": self.restored.is_some()});
        let (reply, receiver) = oneshot::channel();
        events
            .send(Event::Pages {
                packet,
                present: !applied,
                reply,
            })
            .await
            .map_err(|_| "Layout owner closed")?;
        if !receiver.await.map_err(|_| "Publication cancelled")?? {
            return Err("Page owner rejected the prepared spread".into());
        }
        self.publish_snapshot_ranges().await;
        self.presented = Some(spread);
        #[cfg(feature = "perf_metrics")]
        if !applied {
            self.observe_snapshot();
        }
        #[cfg(all(debug_assertions, feature = "trace_logs"))]
        tracing::trace!(generation = self.request.generation, spread, applied, window = ?window,
            finalized = self.cursor.pages().len(), eof = self.eof, "Spread presented");
        Ok(())
    }

    /// Send the finalized neighbours of the presented spread that the page owner
    /// does not hold yet, keeping its current spread. Returns whether it sent.
    pub(super) async fn refresh(&mut self, events: &mpsc::Sender<Event>) -> Result<bool, String> {
        let Some(spread) = self.presented else {
            return Ok(false);
        };
        let missing =
            (spread.saturating_sub(self.columns)..spread + 2 * self.columns).any(|index| {
                matches!(self.cursor.page(index), PageState::Ready(_))
                    && !self.sent.contains(&index)
            });
        if missing {
            self.present(spread, true, 0, None, events).await?;
        }
        Ok(missing)
    }

    /// Publish finalized catalogue entries without changing the window.
    pub(super) async fn announce(
        &mut self,
        signature: Option<&str>,
        events: &mpsc::Sender<Event>,
    ) -> Result<(), String> {
        let packet = json!({"catalogue": self.catalogue(signature), "window": [], "present": null, "snapshot": self.restored.is_some()});
        let (reply, receiver) = oneshot::channel();
        events
            .send(Event::Pages {
                packet,
                present: false,
                reply,
            })
            .await
            .map_err(|_| "Layout owner closed")?;
        receiver.await.map_err(|_| "Publication cancelled")??;
        Ok(())
    }

    /// Unpublished catalogue suffix: body start `[block, atom]` (null on a
    /// footer-only page) and note fragments `[note, atom, unit, end atom, end unit]`.
    fn catalogue(&mut self, signature: Option<&str>) -> Value {
        let pages = self.cursor.pages();
        let offset = self.published;
        let entries: Vec<Value> = pages[offset..]
            .iter()
            .map(|page| {
                let start = (!page.body.is_empty())
                    .then_some([page.source.start.block, page.source.start.atom]);
                let notes: Vec<Value> = page
                    .notes
                    .iter()
                    .filter_map(|fragment| {
                        let source = fragment.source?;
                        let from = utf16(self.index, source.start)?;
                        let to = utf16(self.index, source.end)?;
                        Some(json!([fragment.note, from[0], from[1], to[0], to[1]]))
                    })
                    .collect();
                json!([start, notes])
            })
            .collect();
        self.published = pages.len();
        let ids: Option<Vec<&str>> = (offset == 0).then(|| {
            self.request
                .reflow
                .doc
                .notes
                .iter()
                .map(|note| note.id.as_str())
                .collect()
        });
        // The first page packet supplies its header total, but TOC consumers
        // only receive their entries after the matching spread was acknowledged.
        let toc = if self
            .restored
            .as_ref()
            .is_some_and(|record| record.staged.is_some())
        {
            std::collections::BTreeMap::new()
        } else {
            std::mem::take(&mut self.toc_updates)
        };
        json!({"offset": offset, "pages": entries, "done": self.eof,
            "total": self.eof.then_some(pages.len()), "sig": signature, "ids": ids,
            "toc": toc, "toc_reset":offset==0})
    }

    fn regenerate(&mut self, ordinal: u32) -> Result<Regenerated, String> {
        let mut prepared = blocks::prepare(
            self.index,
            &mut self.emitter,
            Scope::Body,
            ordinal,
            self.frame.col_w,
        )?;
        let markers = self.markers(ordinal)?;
        self.bind(&mut prepared, &markers)?;
        prepared
            .paragraphs
            .into_iter()
            .map(|para| {
                let element = para.element;
                let (lines, entries) = self.generate(para)?;
                Ok((element, lines, entries))
            })
            .collect()
    }

    /// Regenerate the text lines and note entries shown by `page`.
    fn page_inputs(&mut self, page: &Page) -> Result<(Texts, NoteEntries), String> {
        let mut texts = Texts::new();
        for fragment in &page.body {
            for line in fragment.first_line..fragment.last_line {
                let Some(Origin::Line { block, .. }) = self.origin(line) else {
                    continue;
                };
                if let std::collections::hash_map::Entry::Vacant(slot) = texts.entry(block) {
                    slot.insert(self.regenerate(block)?);
                }
            }
        }
        let mut notes = NoteEntries::new();
        for fragment in &page.notes {
            if notes.contains_key(&fragment.note) {
                continue;
            }
            let mut prepared = blocks::prepare(
                self.index,
                &mut self.emitter,
                Scope::Note(fragment.note),
                0,
                self.frame.col_w,
            )?;
            self.bind(&mut prepared, &HashMap::new())?;
            let para = prepared
                .paragraphs
                .into_iter()
                .next()
                .ok_or("Note without its paragraph")?;
            notes.insert(fragment.note, (para.element, para.entries));
        }
        Ok((texts, notes))
    }

    /// Compose one finalized page as ready HTML with its page-owner map.
    fn compose(&mut self, index: usize) -> Result<Value, String> {
        let PageState::Ready(page) = self.cursor.page(index) else {
            return Err("Composed page is not finalized".into());
        };
        let page: Page = page.clone();
        let (texts, notes) = self.page_inputs(&page)?;
        let body = body_parts(&page, |line| self.origin(line), &self.tables, &texts)?;
        let mut footer = Vec::with_capacity(page.notes.len());
        for fragment in &page.notes {
            let layout = self
                .flow
                .note_layouts
                .get(fragment.note as usize)
                .and_then(Option::as_ref)
                .ok_or("Missing retained note layout")?;
            if self.restored.is_some()
                && layout
                    .fragment(fragment.line_from, fragment.line_to)
                    .map(|part| part.source)
                    != fragment.source
            {
                return Err("Changed snapshot note fragment coverage".into());
            }
            let (element, entries) = notes.get(&fragment.note).ok_or("Missing note entries")?;
            footer.push(Footer {
                note: fragment.note,
                occurrence: fragment.occurrence,
                lines: Lines {
                    element: *element,
                    lines: layout.lines(),
                    entries,
                    from: fragment.line_from as usize,
                    to: fragment.line_to as usize,
                },
            });
        }
        let fits = &self.fits;
        let reflow = &self.request.reflow;
        let resources = Resources {
            url: &|href| reflow.resources.url(href),
            fit: &|element| fits.get(&element).copied(),
        };
        let ready = Composer::new(&mut self.emitter, &reflow.source, &resources)
            .page(&page, &body, &footer)?;
        Ok(
            json!({"index": ready.index, "content": ready.content, "foot": ready.foot,
            "anchor": ready.anchor, "map": js_map(self.index, &ready.map)?}),
        )
    }
}

/// Body parts of `page` in flow order: runs of regenerated lines, objects,
/// leaves and table parts.
fn body_parts<'a>(
    page: &Page,
    origin: impl Fn(usize) -> Option<Origin>,
    tables: &'a [Resolved],
    texts: &'a Texts,
) -> Result<Vec<Body<'a>>, String> {
    let mut body: Vec<Body<'_>> = Vec::new();
    for fragment in &page.body {
        if let Content::Table { repeat, .. } = fragment.content {
            let (
                Some(Origin::Table { model, part: first }),
                Some(Origin::Table { part: last, .. }),
            ) = (
                origin(fragment.first_line),
                fragment.last_line.checked_sub(1).and_then(&origin),
            )
            else {
                return Err("Table fragment without table lines".into());
            };
            let resolved = tables
                .get(model as usize)
                .ok_or("Missing selected table model")?;
            let geometry = &resolved.geometry;
            body.push(Body::Table(TablePart {
                grid: &resolved.grid,
                geometry,
                start: geometry
                    .parts
                    .get(first as usize)
                    .ok_or("Missing first table cut")?
                    .start,
                end: geometry
                    .parts
                    .get(last as usize)
                    .ok_or("Missing last table cut")?
                    .end,
                repeat,
            }));
            continue;
        }
        for line in fragment.first_line..fragment.last_line {
            match origin(line).ok_or("Unknown flow line")? {
                Origin::Line {
                    block,
                    paragraph,
                    line,
                } => {
                    let (element, lines, entries) = texts
                        .get(&block)
                        .and_then(|block| block.get(paragraph as usize))
                        .ok_or("Missing regenerated paragraph")?;
                    let index = line as usize;
                    if index >= lines.len() {
                        return Err("Regenerated paragraph lost a line".into());
                    }
                    match body.last_mut() {
                        Some(Body::Lines(open)) if open.element == *element && open.to == index => {
                            open.to += 1;
                        }
                        _ => body.push(Body::Lines(Lines {
                            element: *element,
                            lines,
                            entries,
                            from: index,
                            to: index + 1,
                        })),
                    }
                }
                Origin::Object(element) => body.push(Body::Object(element)),
                Origin::Leaf(element) => body.push(Body::Leaf(element)),
                Origin::Table { .. } => return Err("Table line outside a table fragment".into()),
            }
        }
    }
    Ok(body)
}
