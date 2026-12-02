//! Encounter-driven continuation of the existing compatibility line generator.

mod references;
mod source;
pub mod text;

use std::collections::{BTreeMap, HashMap, VecDeque};

use super::{
    Ctx, FaceReq, Flow, ImageGeometry, Kind, LayoutParams, RoleFonts, SheetSet, TableGeometry,
};
use crate::dom::{Block, Document, Inline, Section};
use crate::metrics::FontMetrics;
use crate::style::reader::defaults::Defaults;
use source::{Entry, Kind as EntryKind, Source};

/// Font and resource demand of one encountered body block and its referenced notes.
#[derive(Debug)]
pub struct Demand {
    /// Existing semantic body-block ordinal, used by the measurement host.
    pub block: u32,
    /// Note ordinals encountered for the first time.
    pub notes: Vec<u32>,
    /// Exact faces and glyphs required before consuming this block.
    pub faces: Vec<FaceReq>,
    /// Whether this block or a newly referenced note needs resource geometry.
    pub resources: bool,
}

struct Prepared<'a> {
    block: u32,
    entry: Entry<'a>,
    notes: Vec<u32>,
    anchors: Vec<String>,
}

/// One source traversal with a queue of encountered, measured blocks awaiting layout.
/// Entries borrow the loaded source; accepted prefixes are never traversed again.
pub struct Cursor<'a> {
    doc: &'a Document,
    roles: &'a RoleFonts<'a>,
    source: Source<'a>,
    pending: VecDeque<Prepared<'a>>,
    scanned: u32,
    source_anchors: Vec<String>,
    note_index: HashMap<&'a str, u32>,
    note_seen: Vec<bool>,
    styles: Defaults,
    role_styles: Defaults,
    engine: Option<super::styled::StyleEngine<'a>>,
    flow: Flow,
    block: u32,
    anchors: Vec<String>,
    atoms: Vec<super::line::greedy::Item>,
    groups: Vec<f32>,
    images: super::images::ImageMap,
    tables: BTreeMap<(u32, u32), TableGeometry>,
}

impl<'a> Cursor<'a> {
    /// Start the native generator without resolving distant block faces.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    #[must_use]
    pub fn new(
        doc: &'a Document,
        roles: &'a RoleFonts<'a>,
        sheets: &'a SheetSet,
        params: &LayoutParams,
    ) -> Self {
        let styles = Defaults::new(params);
        let role_params = LayoutParams {
            line_height: roles.size * roles.line_height,
            note_line_height: roles.size * roles.note_scale * roles.note_line_height,
            ..*params
        };
        let role_styles = if params.line_height.to_bits() == role_params.line_height.to_bits()
            && params.note_line_height.to_bits() == role_params.note_line_height.to_bits()
        {
            styles
        } else {
            Defaults::new(&role_params)
        };
        let engine = (!doc.stylesheets.is_empty()).then(|| {
            super::styled::StyleEngine::new(
                sheets,
                roles.size,
                roles.size * roles.line_height,
                params.col_width,
                params.root_font_size,
            )
        });
        Self {
            doc,
            roles,
            source: Source::new(doc),
            pending: VecDeque::new(),
            scanned: 0,
            source_anchors: Vec::new(),
            note_index: doc
                .notes
                .iter()
                .enumerate()
                .map(|(i, note)| (note.id.as_str(), u32::try_from(i).unwrap_or(u32::MAX)))
                .collect(),
            note_seen: vec![false; doc.notes.len()],
            styles,
            role_styles,
            engine,
            flow: Flow {
                footer_overhead: styles.footer.padding_top + styles.footer.borders[0],
                note_layouts: vec![None; doc.notes.len()],
                ..Flow::default()
            },
            block: 0,
            anchors: Vec::new(),
            atoms: Vec::new(),
            groups: Vec::new(),
            images: BTreeMap::new(),
            tables: BTreeMap::new(),
        }
    }

    /// Queue a bounded batch without generating lines or replaying earlier source entries.
    /// Before the first paint, a resource-bearing block also ends the lookahead.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn batch(
        &mut self,
        limit: usize,
        byte_limit: usize,
        stop_at_resource: bool,
    ) -> Vec<Demand> {
        let mut batch = Vec::new();
        let mut used = 0;
        while batch.len() < limit {
            let Some(entry) = self.source.prepare(&mut self.source_anchors) else {
                break;
            };
            if let (true, Block::Styled { key, inner }, Some(engine)) =
                (entry.styled, entry.block, self.engine.as_mut())
            {
                if engine
                    .block_style(entry.fragment, key, super::styled::has_text(inner))
                    .display_none
                {
                    self.source.consume();
                    continue;
                }
            }
            let mut references = Vec::new();
            let mut resources = false;
            match (entry.kind, entry.block) {
                (EntryKind::Heading, Block::Section(section)) => {
                    for line in &section.title {
                        resources |= references::inlines(line, &mut references);
                    }
                }
                (EntryKind::Gap, _) => {}
                _ => resources = references::block(entry.block, &mut references),
            }
            let mut notes: Vec<_> = references
                .into_iter()
                .filter_map(|id| self.note_index.get(id).copied())
                .filter(|index| !self.note_seen[*index as usize])
                .collect();
            notes.sort_unstable();
            notes.dedup();
            for &index in &notes {
                self.note_seen[index as usize] = true;
                for block in &self.doc.notes[index as usize].content {
                    if let Block::Paragraph(items) | Block::Subtitle(items) = block {
                        resources |= references::inlines(items, &mut Vec::new());
                        used += text_bytes(items);
                    }
                }
            }
            let faces = self.demand_faces(entry, &notes, &mut used, byte_limit);
            #[cfg(all(debug_assertions, feature = "trace_logs"))]
            tracing::trace!(block = self.scanned, notes = ?notes, faces = faces.len(), "Encountered layout demand");
            self.pending.push_back(Prepared {
                block: self.scanned,
                entry,
                notes: notes.clone(),
                anchors: std::mem::take(&mut self.source_anchors),
            });
            batch.push(Demand {
                block: self.scanned,
                notes,
                faces,
                resources,
            });
            self.scanned += 1;
            self.source.consume();
            if used >= byte_limit || (stop_at_resource && resources) {
                break;
            }
        }
        batch
    }

    fn demand_faces(
        &mut self,
        entry: Entry<'a>,
        notes: &[u32],
        used: &mut usize,
        byte_limit: usize,
    ) -> Vec<FaceReq> {
        let heading;
        let blocks = match (entry.kind, entry.block) {
            (EntryKind::Heading, Block::Section(section)) => {
                *used += section
                    .title
                    .iter()
                    .map(|line| text_bytes(line))
                    .sum::<usize>();
                heading = Block::Section(Section {
                    title: section.title.clone(),
                    ..Section::default()
                });
                std::slice::from_ref(&heading)
            }
            (EntryKind::Gap, _) => &[],
            (_, Block::Paragraph(line) | Block::Subtitle(line)) => {
                *used += text_bytes(line);
                std::slice::from_ref(entry.block)
            }
            (_, Block::Image { .. } | Block::Cover { .. } | Block::EmptyLine) => {
                std::slice::from_ref(entry.block)
            }
            (_, Block::Table(table)) => {
                *used += table
                    .rows
                    .iter()
                    .flat_map(|row| &row.cells)
                    .map(|cell| text_bytes(&cell.content))
                    .sum::<usize>();
                std::slice::from_ref(entry.block)
            }
            _ => {
                *used += byte_limit;
                std::slice::from_ref(entry.block)
            }
        };
        let mut faces = self.roles.requests_with(
            &self.role_styles,
            blocks,
            notes.iter().map(|index| &self.doc.notes[*index as usize]),
            entry.level,
            matches!(entry.kind, EntryKind::CiteText),
        );
        if let Some(engine) = &mut self.engine {
            if entry.styled {
                faces.extend(engine.faces_for(
                    entry.block,
                    entry.fragment,
                    self.styles.sup_scale,
                    self.styles.code_scale,
                ));
            }
            for face in &mut faces {
                face.glyphs = None;
                if face.family.is_empty() {
                    self.roles.body.clone_into(&mut face.family);
                }
            }
        }
        faces
    }

    /// Retain accepted resource geometry once for all queued blocks and note references.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn add_geometry(&mut self, images: Vec<ImageGeometry>, tables: Vec<TableGeometry>) {
        self.images.extend(
            images
                .into_iter()
                .map(|image| ((image.note, image.block, image.atom), image)),
        );
        self.tables.extend(
            tables
                .into_iter()
                .map(|table| ((table.block, table.atom), table)),
        );
    }

    /// Append the next encountered block using already accepted font and resource metrics.
    /// Referenced notes must first be supplied through `accept_note`. Missing resource
    /// or note geometry and sparse glyph misses fail the block.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn advance(&mut self, params: &LayoutParams, metrics: &FontMetrics) -> Option<()> {
        let prepared = self.pending.pop_front()?;
        if prepared.block != self.block {
            return None;
        }
        let entry = prepared.entry;
        let table_map = self
            .tables
            .range((self.block, 0)..=(self.block, u32::MAX))
            .map(|(key, value)| (*key, value))
            .collect();
        if prepared.notes.iter().any(|&index| {
            self.flow
                .note_layouts
                .get(index as usize)
                .is_none_or(Option::is_none)
        }) {
            return None;
        }
        self.anchors.extend(prepared.anchors);
        let mut context = Ctx {
            p: params,
            styles: self.styles,
            m: metrics,
            images: &self.images,
            tables: &table_map,
            note_scope: None,
            missing_geometry: false,
            retain_text_lines: false,
            flow: std::mem::take(&mut self.flow),
            note_index: &self.note_index,
            block: self.block,
            pending_anchors: std::mem::take(&mut self.anchors),
            atom_buf: std::mem::take(&mut self.atoms),
            group_buf: std::mem::take(&mut self.groups),
        };
        match (entry.kind, entry.block) {
            (EntryKind::Heading, Block::Section(section)) => {
                let mut title = Vec::new();
                for (index, line) in section.title.iter().enumerate() {
                    if index > 0 {
                        title.push(Inline::LineBreak);
                    }
                    title.extend(line.iter().cloned());
                }
                super::para(&title, Kind::Heading(entry.level.clamp(2, 6)), &mut context);
            }
            (EntryKind::CiteText, block) => {
                super::cite_children(std::slice::from_ref(block), entry.level, &mut context);
            }
            (EntryKind::Gap, _) => {
                super::leaf_line(self.styles.gap, 0, &mut context);
                context.block += 1;
            }
            _ => super::walk(
                std::slice::from_ref(entry.block),
                entry.level,
                &mut context,
                entry.fragment,
                &mut self.engine.as_mut().filter(|_| entry.styled),
            ),
        }
        let valid = !context.missing_geometry
            && context.block == prepared.block + 1
            && !metrics.sparse_fallback_used();
        self.block = context.block;
        self.flow = context.flow;
        self.flow.blocks = self.block;
        if let Some(engine) = &self.engine {
            self.flow.style_red.extend(
                engine
                    .diag
                    .red
                    .iter()
                    .skip(self.flow.style_red.len())
                    .cloned(),
            );
        }
        self.anchors = context.pending_anchors;
        self.atoms = context.atom_buf;
        self.groups = context.group_buf;
        valid.then_some(())
    }

    /// Notes the next pending block references; each needs a layout before it advances.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    #[must_use]
    pub fn next_notes(&self) -> &[u32] {
        self.pending
            .front()
            .map_or(&[], |prepared| prepared.notes.as_slice())
    }

    /// Whether a source note already has its retained layout.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    #[must_use]
    pub fn has_note(&self, note: u32) -> bool {
        self.flow
            .note_layouts
            .get(note as usize)
            .is_some_and(Option::is_some)
    }

    /// Accept one encountered note's shared-generator result before its body block.
    ///
    /// # Errors
    /// Rejects notes not requested by this cursor and duplicate publication.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(level = "trace", skip_all)
    )]
    pub fn accept_note(
        &mut self,
        layout: super::notes::NoteLayout,
    ) -> Result<(), super::notes::Error> {
        let note = layout.note() as usize;
        if !self.note_seen.get(note).copied().unwrap_or(false) {
            return Err(super::notes::Error::Source);
        }
        let slot = self
            .flow
            .note_layouts
            .get_mut(note)
            .ok_or(super::notes::Error::Source)?;
        if slot.is_some() {
            return Err(super::notes::Error::Source);
        }
        *slot = Some(layout);
        Ok(())
    }

    crate::traceable_const! {
    /// Number of encountered body blocks; final after an empty batch proves source EOF.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    #[must_use]
    pub fn encountered(&self) -> u32 {
        self.scanned
    }
    }

    crate::traceable_const! {
    /// Number of consumed body blocks, including separators and empty blocks.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    #[must_use]
    pub fn block_count(&self) -> u32 {
        self.block
    }
    }

    crate::traceable_const! {
    /// Stable accumulated lines and retained note layouts; the allocator consumes
    /// only the new line suffix and reads note lines from the retained layouts.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    #[must_use]
    pub fn flow(&self) -> &Flow {
        &self.flow
    }
    }

    /// Accepted image and table measurements in source-address order, independent
    /// of batch boundaries; the completed-result record compares them exactly.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn geometry(
        &self,
    ) -> (
        impl Iterator<Item = &ImageGeometry> + '_,
        impl Iterator<Item = &TableGeometry> + '_,
    ) {
        (self.images.values(), self.tables.values())
    }
}

fn text_bytes(items: &[Inline]) -> usize {
    items
        .iter()
        .map(|item| match item {
            Inline::Text(text) => text.len(),
            Inline::Strong(c)
            | Inline::Emphasis(c)
            | Inline::Code(c)
            | Inline::Underline(c)
            | Inline::Strikethrough(c)
            | Inline::Subscript(c)
            | Inline::Superscript(c)
            | Inline::Styled { content: c, .. }
            | Inline::Link { content: c, .. } => text_bytes(c),
            Inline::Image { .. } | Inline::LineBreak => 0,
        })
        .sum()
}
