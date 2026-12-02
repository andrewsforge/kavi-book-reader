//! Face requests from shared role styles for the synchronous compatibility walker.

use std::collections::BTreeSet;

use super::{FaceReq, LayoutParams, NOTE_FAMILY};
use crate::dom::{Block, Document, Inline, LinkKind, NoteSection};
use crate::style::computed::ComputedStyle;
use crate::style::reader::{defaults::Defaults, ReaderStyle, CODE_FAMILY, DEFAULT_ROOT_SIZE};

/// Family index reserved for section headings.
pub const HEADING_FAMILY: u16 = u16::MAX - 1;
/// Family index reserved for verse lines.
pub const VERSE_FAMILY: u16 = u16::MAX - 2;
/// Family index reserved for the existing monospace code stack.
pub const MONOSPACE_FAMILY: u16 = u16::MAX - 3;

/// Existing reader font selection and independent body/note spacing.
pub struct RoleFonts<'a> {
    /// Body family stack.
    pub body: &'a str,
    /// Heading family stack.
    pub heading: &'a str,
    /// Note family stack.
    pub note: &'a str,
    /// Verse family stack.
    pub verse: &'a str,
    /// Body size in CSS pixels.
    pub size: f32,
    /// Component scale factors.
    pub heading_scale: f32,
    pub note_scale: f32,
    pub verse_scale: f32,
    /// Unitless body and note line spacing.
    pub line_height: f32,
    pub note_line_height: f32,
}

impl RoleFonts<'_> {
    crate::traceable_const! {
    /// The shared geometry description for this selection and measured root size.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    #[must_use]
    pub fn description(&self, root_size: f32) -> ReaderStyle {
        ReaderStyle {
            font_size: self.size,
            line_height: self.line_height,
            note_line_height: self.note_line_height,
            heading_scale: self.heading_scale,
            note_scale: self.note_scale,
            verse_scale: self.verse_scale,
            root_size,
        }
    }
    }

    /// Compatibility collection for the existing whole-flow consumer.
    /// Incremental consumers use encountered element chains through `Resolver`.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    #[must_use]
    pub fn requests(&self, doc: &Document) -> Vec<FaceReq> {
        let mut requests = self.requests_for(&doc.body, &doc.notes);
        if !doc.stylesheets.is_empty() {
            // Authored compatibility lookups may borrow a nearby standard face.
            for request in &mut requests {
                request.glyphs = None;
            }
        }
        requests
    }

    /// Collect standard faces only from the supplied encountered blocks and notes.
    /// Standard roles use shared recipes; authored blocks keep their own collector.
    /// Sparse results cover only these inputs and exact role lookups. Authored
    /// compatibility consumers must use `requests`, which retains full tables.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    #[must_use]
    pub fn requests_for(&self, blocks: &[Block], notes: &[NoteSection]) -> Vec<FaceReq> {
        let params = LayoutParams {
            col_width: 1.0,
            root_font_size: DEFAULT_ROOT_SIZE,
            font_size: self.size,
            line_height: self.size * self.line_height,
            scale_heading: self.heading_scale,
            scale_note: self.note_scale,
            scale_verse: self.verse_scale,
            note_line_height: self.size * self.note_scale * self.note_line_height,
        };
        self.requests_with(&Defaults::new(&params), blocks, notes.iter(), 2, false)
    }

    pub(super) fn requests_with<'a>(
        &self,
        styles: &Defaults,
        blocks: &[Block],
        notes: impl IntoIterator<Item = &'a NoteSection>,
        level: u8,
        italic: bool,
    ) -> Vec<FaceReq> {
        let mut collector = Collector {
            fonts: self,
            styles: *styles,
            faces: Vec::new(),
            glyphs: Vec::new(),
            sparse: true,
        };
        collector.blocks(blocks, level, italic);
        for note in notes {
            let style = collector.styles.note;
            let _ = collector.add(style);
            for line in &note.title {
                collector.inlines(
                    line,
                    ComputedStyle {
                        font_size: style.font_size * collector.styles.sup_scale,
                        weight: collector.styles.note_marker_weight,
                        ..style
                    },
                );
            }
            for block in &note.content {
                if let Block::Paragraph(line) | Block::Subtitle(line) = block {
                    collector.inlines(line, style);
                }
            }
        }
        let unique_widths: Vec<_> = collector
            .faces
            .iter()
            .map(|face| {
                collector
                    .faces
                    .iter()
                    .filter(|other| {
                        face.family_idx == other.family_idx
                            && face.size.to_bits() == other.size.to_bits()
                            && face.weight == other.weight
                            && face.italic == other.italic
                    })
                    .count()
                    == 1
            })
            .collect();
        let alphabet = crate::metrics::glyph_set();
        for ((face, glyphs), unique) in collector
            .faces
            .iter_mut()
            .zip(collector.glyphs)
            .zip(unique_widths)
        {
            // Width lookup ignores spacing; ambiguous or empty tables retain full coverage.
            if collector.sparse
                && unique
                && !glyphs.is_empty()
                && glyphs.iter().all(|ch| alphabet.contains(*ch))
            {
                face.glyphs = Some(glyphs.into_iter().collect());
            }
            #[cfg(all(debug_assertions, feature = "trace_logs"))]
            tracing::trace!(family = %face.family, role = face.family_idx, size = face.size,
                weight = face.weight, italic = face.italic, line_height = face.line_height,
                glyphs = face.glyphs.as_deref().unwrap_or(&alphabet).chars().count(),
                "requested role face");
        }
        collector.faces
    }
}

struct Collector<'a, 'f> {
    fonts: &'a RoleFonts<'f>,
    styles: Defaults,
    faces: Vec<FaceReq>,
    glyphs: Vec<BTreeSet<char>>,
    sparse: bool,
}

impl Collector<'_, '_> {
    fn add(&mut self, style: ComputedStyle) -> Option<usize> {
        let spacing = style
            .line_height_factor
            .unwrap_or(style.line_height / style.font_size);
        if style.font_family == 0
            && style.font_size.to_bits() == self.fonts.size.to_bits()
            && matches!(
                (style.weight, style.italic),
                (400 | 700, false) | (400, true)
            )
        {
            return None;
        }
        if let Some(index) = self.faces.iter().position(|face| {
            face.family_idx == style.font_family
                && face.size.to_bits() == style.font_size.to_bits()
                && face.weight == style.weight
                && face.italic == style.italic
                && face.line_height.to_bits() == spacing.to_bits()
        }) {
            return Some(index);
        }
        let family = match style.font_family {
            HEADING_FAMILY => self.fonts.heading,
            NOTE_FAMILY => self.fonts.note,
            VERSE_FAMILY => self.fonts.verse,
            MONOSPACE_FAMILY => CODE_FAMILY,
            _ => self.fonts.body,
        };
        self.faces.push(FaceReq {
            family: family.to_owned(),
            family_idx: style.font_family,
            size: style.font_size,
            weight: style.weight,
            italic: style.italic,
            line_height: spacing,
            glyphs: None,
            line_box: true,
        });
        self.glyphs.push(BTreeSet::new());
        Some(self.faces.len() - 1)
    }

    fn inlines(&mut self, inlines: &[Inline], style: ComputedStyle) {
        if inlines.is_empty() {
            return;
        }
        let face = self.add(style);
        for inline in inlines {
            let mut child = style;
            let children = match inline {
                Inline::Text(text) => {
                    if let Some(index) = face {
                        self.glyphs[index].extend(text.chars());
                    }
                    continue;
                }
                Inline::Strong(children) => {
                    child.weight = super::atoms::strong_weight(style.weight);
                    children
                }
                Inline::Emphasis(children) => {
                    child.italic = true;
                    children
                }
                Inline::Code(children) => {
                    child.font_family = MONOSPACE_FAMILY;
                    child.font_size *= self.styles.code_scale;
                    children
                }
                Inline::Subscript(children) | Inline::Superscript(children) => {
                    child.font_size *= self.styles.sup_scale;
                    children
                }
                Inline::Link {
                    kind: LinkKind::Note,
                    content,
                    ..
                } => {
                    child.font_size *= self.styles.sup_scale;
                    content
                }
                Inline::Underline(children)
                | Inline::Strikethrough(children)
                | Inline::Styled {
                    content: children, ..
                }
                | Inline::Link {
                    content: children, ..
                } => children,
                _ => continue,
            };
            self.inlines(children, child);
        }
    }

    fn blocks(&mut self, blocks: &[Block], level: u8, italic: bool) {
        for block in blocks {
            match block {
                Block::Section(section) => {
                    let mut style = self.styles.headings[usize::from(level.clamp(2, 6) - 1)];
                    style.italic |= italic;
                    for line in &section.title {
                        self.inlines(line, style);
                    }
                    self.blocks(&section.epigraphs, level, italic);
                    self.blocks(&section.children, level.saturating_add(1), italic);
                }
                Block::Paragraph(line) => self.inlines(
                    line,
                    ComputedStyle {
                        italic,
                        ..self.styles.body
                    },
                ),
                Block::Subtitle(line) => self.inlines(line, self.styles.subtitle),
                Block::Cite(children) => {
                    for child in children {
                        match child {
                            Block::Paragraph(line) | Block::Subtitle(line) => self.inlines(
                                line,
                                ComputedStyle {
                                    italic: true,
                                    ..self.styles.body
                                },
                            ),
                            other => self.blocks(std::slice::from_ref(other), level, italic),
                        }
                    }
                }
                Block::Epigraph(children) => self.blocks(children, level, true),
                Block::Poem(poem) => {
                    for line in &poem.title {
                        self.inlines(line, self.styles.subtitle);
                    }
                    self.blocks(&poem.epigraphs, level, italic);
                    for stanza in &poem.stanzas {
                        for line in &stanza.title {
                            self.inlines(line, self.styles.subtitle);
                        }
                        for line in &stanza.verses {
                            self.inlines(
                                line,
                                ComputedStyle {
                                    italic,
                                    ..self.styles.verse
                                },
                            );
                        }
                    }
                    for line in &poem.text_authors {
                        self.inlines(
                            line,
                            ComputedStyle {
                                italic,
                                ..self.styles.body
                            },
                        );
                    }
                }
                Block::Styled { .. } => self.sparse = false,
                Block::Table(_) | Block::Image { .. } | Block::Cover { .. } | Block::EmptyLine => {}
            }
        }
    }
}
