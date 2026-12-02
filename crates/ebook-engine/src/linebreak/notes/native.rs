//! Native complete-unit extents of note text from the measured glyph tables.
//!
//! Notes use the same metric source as body text until the unified browser-unit
//! pipeline is activated: advances come from the role face tables selected by
//! `FontMetrics::face_for`, and line boxes come from the measured note line step.
//! Vertical extents stay with the paragraph.

use crate::html::units::UnitEmitter;
use crate::linebreak::{MONOSPACE_FAMILY, NOTE_FAMILY};
use crate::metrics::units::UnitExtent;
use crate::metrics::FontMetrics;
use crate::source::text::units::{TextUnit, UnitKind};
use crate::source::SourceIndex;
use std::collections::HashMap;

/// Role face of each source element, resolved once per layout revision.
///
/// A face depends only on the element's semantic path and the captured styles,
/// so the many units of one element resolve the style cascade once.
#[derive(Default)]
pub struct Faces(HashMap<usize, Face>);

#[derive(Clone, Copy)]
struct Face {
    family: u16,
    size: f32,
    weight: u16,
    italic: bool,
}

/// Measure one textual unit of a note; objects and breaks have no text advance.
///
/// Every source run covered by the unit uses its own resolved font size, weight and
/// style. Code keeps the monospace role face; other note text uses the note role
/// face, as the note face requests were collected. A collapsible space unit
/// contributes one space of its face; every other whitespace character (no-break,
/// preserved) contributes that face's space width, as for body text.
///
/// # Errors
/// Rejects incomplete source coverage or an element whose style cannot be resolved.
pub(super) fn extent(
    index: &SourceIndex,
    emitter: &mut UnitEmitter<'_, '_>,
    metrics: &FontMetrics,
    faces: &mut Faces,
    unit: &TextUnit,
) -> Result<UnitExtent, &'static str> {
    let first = index
        .runs
        .partition_point(|run| run.text.end <= unit.text.start);
    let mut advance = 0.0;
    let mut covered = unit.text.start;
    for run in &index.runs[first..] {
        if run.text.start >= unit.text.end {
            break;
        }
        let left = run.text.start.max(unit.text.start);
        let right = run.text.end.min(unit.text.end);
        if left != covered {
            return Err("Incomplete note unit source coverage");
        }
        let role = if let Some(face) = faces.0.get(&run.parent) {
            *face
        } else {
            let style = emitter.style(run.parent, true)?;
            let face = Face {
                family: if in_code(index, run.parent, unit.element) {
                    MONOSPACE_FAMILY
                } else {
                    NOTE_FAMILY
                },
                size: style.font_size,
                weight: style.weight,
                italic: style.italic,
            };
            faces.0.insert(run.parent, face);
            face
        };
        let (face, scale, space) =
            metrics.face_for(role.family, role.size, role.weight, role.italic);
        if unit.kind == UnitKind::Space {
            if covered == unit.text.start {
                advance = space.mul_add(scale, advance);
            }
        } else {
            let text = index
                .text
                .get(left..right)
                .ok_or("Invalid note unit text")?;
            advance = text
                .chars()
                .map(|c| {
                    if c.is_whitespace() {
                        space
                    } else {
                        face.advance(c)
                    }
                })
                .sum::<f32>()
                .mul_add(scale, advance);
        }
        covered = right;
    }
    if covered != unit.text.end {
        return Err("Incomplete note unit source coverage");
    }
    Ok(UnitExtent {
        advance,
        ascent: 0.0,
        descent: 0.0,
    })
}

/// Whether `node` is a code element or lies inside one below the note paragraph.
fn in_code(index: &SourceIndex, mut node: usize, paragraph: usize) -> bool {
    while node != paragraph {
        let Some(element) = index.elements.get(node) else {
            return false;
        };
        if element.tag == "code" {
            return true;
        }
        let Some(parent) = element.parent else {
            return false;
        };
        node = parent;
    }
    false
}
