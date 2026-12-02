//! Compatibility metric adapter to the shared addressed greedy generator.

#[cfg(all(debug_assertions, feature = "trace_logs"))]
use super::atoms::SP_BREAK;
use super::atoms::{each_atom_full, INLINE_IMAGE};
use super::line::greedy::{groups, Broken, Greedy, Item, BREAK};
use super::line::{Line, NoteReference, Run};
use super::{Ctx, FlowLine};
use crate::dom::Inline;
use crate::source::{Address, Scope, SourceRange};

/// Break one paragraph with the caller's glyph-table metric mode.
#[allow(clippy::too_many_arguments)]
pub(super) fn break_para(
    inlines: &[Inline],
    width: f32,
    size: f32,
    line_h: f32,
    weight: u16,
    italic: bool,
    family: u16,
    indent: f32,
    before: f32,
    after: f32,
    bi: u32,
    first_atom: u32,
    cx: &mut Ctx<'_>,
) -> u32 {
    let mut atoms = std::mem::take(&mut cx.atom_buf);
    atoms.clear();
    let measured = each_atom_full(
        inlines,
        weight,
        italic,
        size,
        family,
        cx,
        first_atom,
        &mut |width, kind, br, note| {
            let atom = first_atom + u32::try_from(atoms.len()).unwrap_or(u32::MAX);
            let image = (kind == INLINE_IMAGE)
                .then(|| cx.images.get(&(cx.note_scope, cx.block, atom)))
                .flatten();
            atoms.push(Item {
                width,
                kind: if br { BREAK } else { kind },
                join_previous: false,
                note,
                above: image.map_or(0.0, |image| image.above),
                below: image.map_or(0.0, |image| image.below),
            });
        },
    );
    cx.missing_geometry |= !measured;
    let mut group_widths = std::mem::take(&mut cx.group_buf);
    groups(&atoms, &mut group_widths);
    let start = cx.flow.lines.len();
    let address = |i: usize| Address {
        scope: Scope::Body,
        block: bi,
        atom: first_atom + u32::try_from(i).unwrap_or(u32::MAX),
        byte: 0,
    };
    let mut generator = Greedy::default();
    while let Some(line) = generator.next(&atoms, &group_widths, width, indent) {
        let height = if line.runs.is_empty() && !line.explicit {
            0.0
        } else {
            line_h.max(line.above + line.below)
        };
        let index = cx.flow.lines.len();
        let mut notes = Vec::new();
        for &i in &line.runs {
            if let Some(note) = atoms[i].note {
                cx.flow
                    .notes_at
                    .push((u32::try_from(index).unwrap_or(u32::MAX), note));
                if cx.retain_text_lines {
                    notes.push(NoteReference {
                        address: address(i),
                        note,
                    });
                }
                #[cfg(all(debug_assertions, feature = "trace_logs"))]
                tracing::trace!(
                    block = bi,
                    atom = address(line.start).atom,
                    line = index,
                    note,
                    "paragraph note owner"
                );
            }
        }
        let top = if index == start { before } else { 0.0 };
        let bottom = if line.last { after } else { 0.0 };
        cx.flow.lines.push(FlowLine {
            height: height + top + bottom,
            block: bi,
            atom: address(line.start).atom,
            flags: 0,
        });
        // Content-only compatibility note offsets are not canonical source addresses.
        if cx.retain_text_lines && cx.note_scope.is_none() {
            cx.flow.text_lines.push((
                index,
                addressed_line(&line, &atoms, notes, height, (top, bottom), &address),
            ));
        }
    }
    #[cfg(all(debug_assertions, feature = "trace_logs"))]
    tracing::trace!(
        block = bi,
        first_atom,
        atoms = atoms.len(),
        collapsed = atoms.iter().filter(|a| a.kind == SP_BREAK).count(),
        lines = cx.flow.lines.len() - start,
        "paragraph whitespace layout"
    );
    let count = u32::try_from(atoms.len()).unwrap_or(u32::MAX);
    cx.atom_buf = atoms;
    cx.group_buf = group_widths;
    count
}

fn addressed_line(
    line: &Broken,
    atoms: &[Item],
    notes: Vec<NoteReference>,
    height: f32,
    margins: (f32, f32),
    address: &impl Fn(usize) -> Address,
) -> Line {
    Line {
        source: SourceRange {
            start: address(line.start),
            end: address(line.end),
        },
        runs: line
            .runs
            .iter()
            .map(|&i| Run {
                unit: i,
                source: SourceRange {
                    start: address(i),
                    end: address(i + 1),
                },
                advance: atoms[i].width,
                spacing: 0.0,
            })
            .collect(),
        notes,
        advance: line.advance,
        offset: line.indent,
        ascent: None,
        descent: None,
        height,
        before: margins.0,
        after: margins.1,
        final_line: line.last,
        explicit_break: line.explicit,
    }
}
