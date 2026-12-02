//! Per-line footnote heights for the shared page-footer allocator.

use super::super::paragraph::break_para;
use super::super::{Ctx, Flow, LayoutParams, NOTE_FAMILY};
use crate::dom::{Block, Inline};
use crate::metrics::FontMetrics;

/// Footnote height in the footer (note size, column width).
/// Per-line footnote heights (P-008): the lines of its paragraphs at the note size and
/// column width via the same greedy path (NBSP groups apply). The paragraph
/// margin goes into the paragraph's last line (.kavi-foot p margin-bottom .15rem),
/// the inter-footnote margin into the footnote's last line (.note margin-bottom .5rem);
/// the CSS is on a non-collapsing model: Σ lines = footer height.
pub(in crate::linebreak) fn note_lines_of(
    ns: &crate::dom::NoteSection,
    p: &LayoutParams,
    m: &FontMetrics,
    images: &super::super::images::ImageMap,
    tables: &super::super::tables::TableMap<'_>,
    note_index: u32,
    styles: &crate::style::reader::defaults::Defaults,
) -> Option<Vec<f32>> {
    let note = styles.note;
    let size = note.font_size;
    let lh = note.line_height;
    let sup_scale = styles.sup_scale;
    let note_index_map = std::collections::HashMap::new();
    let mut scratch = Ctx {
        p,
        styles: *styles,
        m,
        images,
        tables,
        note_scope: Some(note_index),
        missing_geometry: false,
        retain_text_lines: false,
        flow: Flow::default(),
        note_index: &note_index_map,
        block: 0,
        pending_anchors: Vec::new(),
        atom_buf: Vec::new(),
        group_buf: Vec::new(),
    };
    // Lesson from the reference (lvrend): footnote lines are a product of the SAME
    // mechanism as the main text (enterFootNote wraps the ordinary render) —
    // no separate approximation. We lay out, with break_para, exactly what
    // notes_html renders: one <p> = <sup>marker</sup> + paragraphs separated by a
    // space; the marker is the first line's indent (sup 0.72em of the note size).
    let mut full: Vec<Inline> = Vec::new();
    for (i, b) in ns.content.iter().enumerate() {
        if let Block::Paragraph(line) | Block::Subtitle(line) = b {
            if i > 0 {
                full.push(Inline::Text(" ".to_string()));
            }
            full.extend(line.iter().cloned());
        }
    }
    let marker: String = ns
        .title
        .iter()
        .flat_map(|l| l.iter())
        .filter_map(|i| match i {
            Inline::Text(t) => Some(t.as_str()),
            _ => None,
        })
        .collect();
    // Widths use the footnote font's exact table (--font-note): the footer is laid out
    // with it; the main font's base table produced a false line count.
    let (_, nscale, nspace) = m.face_for(NOTE_FAMILY, size, 400, false);
    let indent = if marker.is_empty() {
        0.0
    } else {
        let (marker_face, marker_scale, _) = m.face_for(
            NOTE_FAMILY,
            size * sup_scale,
            styles.note_marker_weight,
            false,
        );
        // Preserve the existing intermediate rounding used by page geometry.
        let marker_width = marker_face.text_width(&marker) * marker_scale;
        let following_space = nspace * nscale;
        marker_width + following_space
    };
    break_para(
        &full,
        p.col_width,
        size,
        lh,
        400,
        false,
        NOTE_FAMILY,
        indent,
        0.0,
        0.0,
        0,
        0,
        &mut scratch,
    );
    let mut lines: Vec<f32> = scratch
        .flow
        .lines
        .iter()
        .map(|line| line.height.max(lh))
        .collect();
    if lines.is_empty() {
        lines.push(lh);
    }
    if let Some(last) = lines.last_mut() {
        *last += note.after();
    }
    #[cfg(all(debug_assertions, feature = "trace_logs"))]
    tracing::trace!(id = %ns.id, n = lines.len(), size, lh, total = lines.iter().sum::<f32>(), "note_lines_of");
    (!scratch.missing_geometry).then_some(lines)
}
