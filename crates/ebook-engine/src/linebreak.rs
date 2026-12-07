//! Breaking the document into a flow of lines using webview metrics.
//!
//! One greedy selector serves verified complete units and the synchronous
//! glyph-table compatibility APIs. Addressed lines retain consumed ranges,
//! visible runs and references; the compatibility start/height view remains
//! available to the current allocator and clone renderer. No font engine or
//! browser candidate-line search is required.

mod addressed;
mod atoms;
pub mod blocks;
mod children;
mod containers;
pub mod cursor;
mod images;
pub mod line;
pub mod notes;
mod paragraph;
mod roles;
pub mod styled;
mod tables;

use crate::dom::{Block, Document, Inline};
use crate::metrics::FontMetrics;

pub use images::fit as image_fit;

use notes::note_lines_of;
use paragraph::break_para;

/// Renderer version shared by pagination keys and saved-position signatures.
///
/// Published to the `WebView` for saved numeric-page compatibility checks.
///
/// Bump it on any change to the height/line formulas (containers, images,
/// margins), to the parsed block/atom structure fed into layout, to the
/// measured font metrics that drive line breaking (glyph widths, line step),
/// or to the rendering semantics of the delivered page/slot data.
pub const LAYOUT_VERSION: u32 = 64;

/// Layout parameters (parity with CSS `.page`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LayoutParams {
    /// Text column width, px.
    pub col_width: f32,
    /// Measured document-root font size for rem-based box geometry.
    pub root_font_size: f32,
    /// Base font size, px.
    pub font_size: f32,
    /// Line height of the base size, px — the ACTUAL line step from the
    /// webview's DOM measurement (not a formula: `WebKit` lays out the line box its own way).
    pub line_height: f32,
    /// Component scales (1.0 = 100%).
    pub scale_heading: f32,
    pub scale_note: f32,
    pub scale_verse: f32,
    /// Actual line step of the note size from the webview's DOM measurement (0 means
    /// no measurement, fallback `line_height × scale_note`). The footer is rendered with
    /// its own family and size — its line step is measured separately, like the widths.
    pub note_line_height: f32,
}

/// A flow line: its height + the start address in the JS contract.
#[derive(Clone, Copy, Debug)]
pub struct FlowLine {
    pub height: f32,
    pub block: u32,
    pub atom: u32,
    /// Page-break flags ([`BREAK_BEFORE`]/[`BREAK_AFTER`]/[`AVOID_INSIDE`]).
    pub flags: u8,
}

/// `page-break-before: always` — the page closes BEFORE the line.
pub const BREAK_BEFORE: u8 = 1;
/// `page-break-after: always` — the page closes AFTER the line.
pub const BREAK_AFTER: u8 = 2;
/// `page-break-inside: avoid` — the block's lines are placed atomically (if the block fits a page).
pub const AVOID_INSIDE: u8 = 4;

/// Family index of the footnote font (`--font-note`).
///
/// The footer is rendered with its OWN family, with different glyph widths — the
/// footnote line model must be laid out with that font's exact table, otherwise slot
/// windows clip/inflate lines (P-008: the model produced 209 lines against 165 actual —
/// the seams of a hyper-footnote's windows clipped lines off the top and bottom).
pub const NOTE_FAMILY: u16 = u16::MAX;

pub use images::{ImageGeometry, ImageKind};
pub use roles::{RoleFonts, HEADING_FAMILY, MONOSPACE_FAMILY, VERSE_FAMILY};
pub use styled::{collect_faces, strip_display_none, FaceReq, SheetSet};
pub use tables::{
    cells as table_cells, cuts as table_cuts, grid as table_grid, TableGeometry, TablePart,
};

/// The result of breaking the document into lines.
#[derive(Clone, Debug, Default)]
pub struct Flow {
    pub lines: Vec<FlowLine>,
    /// Paragraph-local body records from the synchronous flow APIs, keyed by line index.
    /// The compatibility cursor does not retain this optional view. Container costs,
    /// fixed-height leaves and content-only note offsets remain in their existing owners.
    /// These glyph-mode records lack measured baselines and are not ready line HTML.
    pub text_lines: Vec<(usize, line::Line)>,
    /// Resolved border and padding preceding a nonempty page footer.
    pub footer_overhead: f32,
    /// Page-local frame and header costs for measured table units.
    pub(crate) table_lines: std::collections::BTreeMap<usize, tables::TableLine>,
    /// Lines presenting a block image or cover; the allocator emits them as objects.
    pub(crate) objects: std::collections::BTreeSet<usize>,
    /// Consumed body block count; `(blocks, 0)` is the body EOF address.
    pub blocks: u32,
    /// Footnote references: (line index, source note ordinal).
    pub notes_at: Vec<(u32, u32)>,
    /// Per-line footnote heights of the synchronous flow APIs (laid out at the note
    /// size, P-008): a footnote is a line flow, and the allocator carries the tail
    /// into the footer of the following pages. The measured cursor leaves it empty.
    pub note_lines: Vec<Vec<f32>>,
    /// Complete-unit note records retained by the measured cursor, once per source note.
    /// The allocator reads their line heights and source ranges directly.
    pub note_layouts: Vec<Option<notes::NoteLayout>>,
    /// Anchors `id -> line index` (the section-id is attached to the section's first block).
    pub anchors: Vec<(String, u32)>,
    /// Red flags from the style layer (unsupported units/values) —
    /// a verdict input; empty for the FB2 path.
    pub style_red: Vec<String>,
}

/// Pass context.
pub(crate) struct Ctx<'a> {
    pub(crate) p: &'a LayoutParams,
    pub(crate) styles: crate::style::reader::defaults::Defaults,
    pub(crate) m: &'a FontMetrics,
    pub(crate) images: &'a images::ImageMap,
    pub(crate) tables: &'a tables::TableMap<'a>,
    pub(crate) note_scope: Option<u32>,
    pub(crate) missing_geometry: bool,
    /// Retain addressed body records only for callers that request that result.
    pub(crate) retain_text_lines: bool,
    pub(crate) flow: Flow,
    /// id -> source note ordinal (for `notes_at`).
    pub(crate) note_index: &'a std::collections::HashMap<&'a str, u32>,
    pub(crate) block: u32,
    /// Anchors awaiting the first leaf block (ids of nested sections).
    pub(crate) pending_anchors: Vec<String>,
    /// Reusable buffer of a paragraph's atoms (phase 1 of `break_para`).
    pub(crate) atom_buf: Vec<line::greedy::Item>,
    /// Reusable buffer of non-breaking group widths (NBSP joins).
    pub(crate) group_buf: Vec<f32>,
}

/// Break the document into a flow of lines using measured image and table geometry.
/// Returns `None` if an image or table has no complete matching measurement.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
#[must_use]
pub fn flow(
    doc: &Document,
    p: &LayoutParams,
    m: &FontMetrics,
    images: &[ImageGeometry],
    tables: &[TableGeometry],
) -> Option<Flow> {
    let image_map = images
        .iter()
        .map(|i| ((i.note, i.block, i.atom), *i))
        .collect();
    let table_map = tables
        .iter()
        .map(|table| ((table.block, table.atom), table))
        .collect();
    let note_index = doc
        .notes
        .iter()
        .enumerate()
        .map(|(index, note)| (note.id.as_str(), u32::try_from(index).unwrap_or(u32::MAX)))
        .collect();
    let styles = crate::style::reader::defaults::Defaults::new(p);
    let footer_overhead = styles.footer.padding_top + styles.footer.borders[0];
    let mut cx = Ctx {
        p,
        styles,
        m,
        images: &image_map,
        tables: &table_map,
        note_scope: None,
        missing_geometry: false,
        retain_text_lines: true,
        flow: Flow {
            footer_overhead,
            ..Flow::default()
        },
        note_index: &note_index,
        block: 0,
        pending_anchors: Vec::new(),
        atom_buf: Vec::new(),
        group_buf: Vec::new(),
    };
    // Per-line footnote heights are computed up front (by index from doc.notes).
    for (i, ns) in doc.notes.iter().enumerate() {
        cx.flow.note_lines.push(note_lines_of(
            ns,
            p,
            m,
            &image_map,
            &table_map,
            u32::try_from(i).unwrap_or(u32::MAX),
            &cx.styles,
        )?);
    }
    walk(&doc.body, 2, &mut cx, 0, &mut None);
    cx.flow.blocks = cx.block;
    (!cx.missing_geometry).then_some(cx.flow)
}

/// Break the document into a flow of lines with the style layer (EPUB, P-007):
/// the heights of Styled blocks come from the CSS cascade (`SheetSet::build`).
///
/// Returns `None` if an image or table has no complete matching measurement.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
#[must_use]
pub fn flow_styled(
    doc: &Document,
    p: &LayoutParams,
    m: &FontMetrics,
    sheets: &SheetSet,
    images: &[ImageGeometry],
    tables: &[TableGeometry],
) -> Option<Flow> {
    let image_map = images
        .iter()
        .map(|i| ((i.note, i.block, i.atom), *i))
        .collect();
    let table_map = tables
        .iter()
        .map(|table| ((table.block, table.atom), table))
        .collect();
    let note_index = doc
        .notes
        .iter()
        .enumerate()
        .map(|(index, note)| (note.id.as_str(), u32::try_from(index).unwrap_or(u32::MAX)))
        .collect();
    let styles = crate::style::reader::defaults::Defaults::new(p);
    let footer_overhead = styles.footer.padding_top + styles.footer.borders[0];
    let mut cx = Ctx {
        p,
        styles,
        m,
        images: &image_map,
        tables: &table_map,
        note_scope: None,
        missing_geometry: false,
        retain_text_lines: true,
        flow: Flow {
            footer_overhead,
            ..Flow::default()
        },
        note_index: &note_index,
        block: 0,
        pending_anchors: Vec::new(),
        atom_buf: Vec::new(),
        group_buf: Vec::new(),
    };
    for (i, ns) in doc.notes.iter().enumerate() {
        cx.flow.note_lines.push(note_lines_of(
            ns,
            p,
            m,
            &image_map,
            &table_map,
            u32::try_from(i).unwrap_or(u32::MAX),
            &cx.styles,
        )?);
    }
    let mut eng = styled::StyleEngine::new(
        sheets,
        p.font_size,
        p.line_height,
        p.col_width,
        p.root_font_size,
    );
    // Top-level sections = fragments (spine-items) — numbering for the
    // per-fragment cascade (mirroring the webview's scoping).
    for (i, b) in doc.body.iter().enumerate() {
        let frag = u32::try_from(i).unwrap_or(u32::MAX);
        walk(
            std::slice::from_ref(b),
            2,
            &mut cx,
            frag,
            &mut Some(&mut eng),
        );
    }
    cx.flow.style_red = eng.diag.red;
    cx.flow.blocks = cx.block;
    (!cx.missing_geometry).then_some(cx.flow)
}

#[allow(
    clippy::too_many_lines,
    reason = "exhaustive match-router over Block — a cohesive unit"
)]
fn walk<'a>(
    items: &'a [Block],
    level: u8,
    cx: &mut Ctx<'a>,
    frag: u32,
    eng: &mut Option<&mut styled::StyleEngine<'_>>,
) {
    for b in items {
        match b {
            Block::Section(sec) => {
                if let Some(id) = sec.id.as_deref().filter(|s| !s.is_empty()) {
                    cx.pending_anchors.push(id.to_owned());
                }
                let h_level = level.clamp(2, 6);
                // A section heading is ONE HTML node <h2>line<br/>line</h2>,
                // hence one numbering block too: the lines are joined with a LineBreak
                // (atoms = words + <br>, the atoms() contract). One-block-per-line
                // shifted the numbering on every multi-line chapter — page boundaries
                // hit the wrong blocks ("waves" of divergence across the book).
                if !sec.title.is_empty() {
                    let mut inl: Vec<Inline> = Vec::new();
                    for (i, t) in sec.title.iter().enumerate() {
                        if i > 0 {
                            inl.push(Inline::LineBreak);
                        }
                        inl.extend(t.iter().cloned());
                    }
                    para(&inl, Kind::Heading(h_level), cx);
                }
                walk(&sec.epigraphs, level, cx, frag, eng);
                walk(&sec.children, level.saturating_add(1), cx, frag, eng);
            }
            Block::Paragraph(line) => para(line, Kind::Body, cx),
            Block::Subtitle(line) => para(line, Kind::Subtitle, cx),
            Block::EmptyLine => {
                leaf_line(cx.styles.gap, 0, cx);
                cx.block += 1;
            }
            // A quotation, flattened (mirroring html.rs cite_blocks): wall-of-text
            // paragraphs of dozens of lines are broken by words, like ordinary text.
            Block::Cite(children) => cite_flat(children, level, cx),
            Block::Epigraph(_) | Block::Poem(_) => {
                flush_anchors(cx);
                containers::emit(b, cx.p.col_width, false, level, &mut 0, cx);
                cx.block += 1;
            }
            Block::Image { .. } | Block::Cover { .. } => {
                let height = images::block_height(cx, 0);
                leaf_line(height, 0, cx);
                cx.flow.objects.insert(cx.flow.lines.len() - 1);
                cx.block += 1;
            }
            // EPUB style wrapper: with the style engine, heights come from the cascade;
            // without it (the default path), they follow the inner block.
            Block::Styled { key, inner } => {
                if let Some(e) = eng.as_deref_mut() {
                    styled::walk_styled(key, inner, frag, cx, e);
                } else {
                    walk(std::slice::from_ref(inner), level, cx, frag, &mut None);
                }
            }
            Block::Table(_) => {
                tables::emit(cx, &mut 0);
                cx.block += 1;
            }
        }
    }
}

/// Kinds of leaf paragraphs (metrics/typeface).
#[derive(Clone, Copy)]
enum Kind {
    Body,
    Subtitle,
    Heading(u8),
    Verse,
}

fn flush_anchors(cx: &mut Ctx<'_>) {
    let line = u32::try_from(cx.flow.lines.len()).unwrap_or(u32::MAX);
    for id in cx.pending_anchors.drain(..) {
        cx.flow.anchors.push((id, line));
    }
}

/// A fixed-height leaf line (image/table/empty line).
fn leaf_line(height: f32, atom: u32, cx: &mut Ctx<'_>) {
    flush_anchors(cx);
    cx.flow.lines.push(FlowLine {
        height,
        block: cx.block,
        atom,
        flags: 0,
    });
}

/// An ordinary leaf paragraph (p/h*/subtitle): greedy line breaking.
fn para(inlines: &[Inline], kind: Kind, cx: &mut Ctx<'_>) {
    flush_anchors(cx);
    para_at(inlines, kind, cx.p.col_width, false, 0, cx);
    cx.block += 1;
}

fn para_at(
    inlines: &[Inline],
    kind: Kind,
    width: f32,
    inherited_italic: bool,
    first_atom: u32,
    cx: &mut Ctx<'_>,
) -> u32 {
    let style = match kind {
        Kind::Body => cx.styles.body,
        Kind::Subtitle => cx.styles.subtitle,
        Kind::Heading(level) => cx.styles.headings[usize::from(level.clamp(1, 6) - 1)],
        Kind::Verse => cx.styles.verse,
    };
    let italic = inherited_italic || style.italic;
    let line_height = cx.m.line_step(
        style.font_family,
        style.font_size,
        style.weight,
        italic,
        style.line_height,
    );
    break_para(
        inlines,
        width - style.horizontal_inset(),
        style.font_size,
        line_height,
        style.weight,
        italic,
        style.font_family,
        style.text_indent,
        style.before(),
        style.after(),
        cx.block,
        first_atom,
        cx,
    )
}

/// A quotation as flat blocks: <div class="cite-gap"> + p.in-cite paragraphs + gap.
fn cite_flat<'a>(children: &'a [Block], level: u8, cx: &mut Ctx<'a>) {
    leaf_line(cx.styles.gap, 0, cx);
    cx.block += 1; // cite-gap
    cite_children(children, level, cx);
    leaf_line(cx.styles.gap, 0, cx);
    cx.block += 1; // cite-gap
}

/// Flat quotation paragraphs use the same resolved box as their semantic CSS.
fn cite_children<'a>(children: &'a [Block], level: u8, cx: &mut Ctx<'a>) {
    for block in children {
        match block {
            Block::Paragraph(line) | Block::Subtitle(line) => {
                let style = if matches!(block, Block::Subtitle(_)) {
                    cx.styles.cite_subtitle
                } else {
                    cx.styles.cite
                };
                flush_anchors(cx);
                break_para(
                    line,
                    cx.p.col_width - style.horizontal_inset(),
                    style.font_size,
                    style.line_height,
                    style.weight,
                    style.italic,
                    style.font_family,
                    style.text_indent,
                    style.before(),
                    style.after(),
                    cx.block,
                    0,
                    cx,
                );
                cx.block += 1;
            }
            Block::Cite(inner) => cite_children(inner, level, cx),
            other => walk(std::slice::from_ref(other), level, cx, 0, &mut None),
        }
    }
}
