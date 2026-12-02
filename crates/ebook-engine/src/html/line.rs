//! Ready native line HTML using the exact measured ordinary-inline fragments.

use super::page::{Kind, Piece};
use super::subtree::utf16;
use crate::linebreak::cursor::text::Entry;
use crate::linebreak::line::Line;
use crate::source::text::units::UnitKind;
use std::fmt::Write;

/// Out-of-flow holder of an omitted boundary space: it takes no advance, line
/// box or bidi position.
const SEAM: &str = "<span data-kavi-seam=\"\" style=\"position:absolute!important;width:0!important;height:0!important;overflow:hidden!important;white-space:pre!important;\">";

/// Writes an object unit's HTML and its source pieces.
pub(crate) type ObjectWriter<'w> =
    dyn FnMut(&Entry, &mut String, &mut Vec<Piece>) -> Result<(), &'static str> + 'w;

/// Emit one finalized line without asking the browser to choose another break.
///
/// The caller retains the paragraph context and box geometry. Line wrappers
/// override inherited alignment/indentation; measured units retain their inline
/// styling and logical source order. Object rendering is supplied by its owner.
///
/// # Errors
/// Rejects missing/mismatched fragments and objects without a supplied emitter.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn emit(line: &Line, entries: &[Entry]) -> Result<String, &'static str> {
    let mut out = String::new();
    write(
        line,
        entries,
        "",
        &mut |_, _, _| Err("Object line requires its resource emitter"),
        &mut out,
        &mut Vec::new(),
    )?;
    Ok(out)
}

/// Write one line and append its source pieces in `textContent` order.
///
/// Consumed units without a visible run stay at their seam: a boundary space is
/// written as its own text in an out-of-flow, zero-width holder, so words on
/// both sides of a line seam stay apart in `textContent` while the line
/// wrappers add no characters and the layout is unchanged; a source `br` is an
/// empty [`Kind::Break`] piece.
/// `text` is the source index text; with an empty string the pieces carry no
/// unit counts and serve only callers that discard them.
pub(crate) fn write(
    line: &Line,
    entries: &[Entry],
    text: &str,
    object: &mut ObjectWriter<'_>,
    out: &mut String,
    pieces: &mut Vec<Piece>,
) -> Result<(), &'static str> {
    let ascent = line
        .ascent
        .ok_or("Line output requires a measured baseline")?;
    write!(out,
        "<span class=\"kavi-l\" style=\"text-indent:{}px!important;height:{}px!important;\"><span class=\"kavi-p\"><span class=\"kavi-s\" aria-hidden=\"true\" style=\"height:{}px!important;\"></span>",
        line.offset, line.height, ascent
    ).map_err(|_| "Line HTML formatting failed")?;
    // Units consumed by this line without a visible run, in source order.
    let inside = |entry: &Entry| {
        entry.unit.source.start >= line.source.start && entry.unit.source.end <= line.source.end
    };
    let skipped = |out: &mut String, pieces: &mut Vec<Piece>, units: &[Entry]| {
        for entry in units.iter().filter(|entry| inside(entry)) {
            let (kind, seam) = match entry.unit.kind {
                UnitKind::Break => (Kind::Break, None),
                UnitKind::Space => (Kind::Space, Some(" ")),
                UnitKind::Sticky | UnitKind::Preserved => {
                    (Kind::Text, text.get(entry.unit.text.clone()))
                }
                _ => (Kind::Hidden, None),
            };
            // An omitted boundary space keeps its text out of flow: words on both
            // sides of a seam stay apart in `textContent` without any advance.
            let units = seam.filter(|seam| !seam.is_empty()).map_or(0, |seam| {
                out.push_str(SEAM);
                super::inline::escape_text(seam, out);
                out.push_str("</span>");
                utf16(seam)
            });
            pieces.push(Piece {
                source: entry.unit.source,
                units,
                kind: if units == 0 && kind != Kind::Break {
                    Kind::Hidden
                } else {
                    kind
                },
            });
        }
    };
    let mut previous: Option<usize> = None;
    for run in &line.runs {
        let entry = entries.get(run.unit).ok_or("Unknown line unit")?;
        if run.source != entry.unit.source {
            return Err("Line fragment source mismatch");
        }
        let gap = previous.map_or_else(
            || {
                let before = entries[..run.unit]
                    .iter()
                    .rev()
                    .take_while(|entry| inside(entry))
                    .count();
                run.unit - before..run.unit
            },
            |unit| unit + 1..run.unit,
        );
        skipped(
            out,
            pieces,
            entries.get(gap).ok_or("Invalid line unit order")?,
        );
        previous = Some(run.unit);
        if entry.unit.kind == UnitKind::Object {
            object(entry, out, pieces)?;
            continue;
        }
        let input = entry
            .input
            .as_ref()
            .ok_or("Textual line unit requires its measured fragment")?;
        if entry.unit.kind == UnitKind::Space && run.spacing > 0.0 {
            // Word spacing preserves ordinary inline bidi participation.
            write!(
                out,
                "<span style=\"word-spacing:{}px!important;\">{}</span>",
                run.spacing, input.html
            )
            .map_err(|_| "Line space formatting failed")?;
        } else {
            out.push_str(&input.html);
        }
        let (kind, units) = match entry.unit.kind {
            UnitKind::Space => (Kind::Space, 1),
            UnitKind::Marker => (Kind::Marker, units(text, entry)),
            _ => (Kind::Text, units(text, entry)),
        };
        pieces.push(Piece {
            source: entry.unit.source,
            units,
            kind,
        });
    }
    let trailing = previous.map_or(entries, |unit| {
        let after = entries[unit + 1..]
            .iter()
            .take_while(|entry| inside(entry))
            .count();
        &entries[unit + 1..=unit + after]
    });
    skipped(out, pieces, trailing);
    out.push_str("</span></span>");
    Ok(())
}

fn units(text: &str, entry: &Entry) -> u32 {
    text.get(entry.unit.text.clone()).map_or(0, utf16)
}
