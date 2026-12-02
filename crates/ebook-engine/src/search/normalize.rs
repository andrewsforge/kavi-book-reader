//! Scalar normalization with reversible original ranges and retained edge spaces.

use crate::source::{text::TextView, Address, AtomKind, SourceIndex, SourceRange};
use std::ops::Range;

pub(super) fn query(value: &str) -> String {
    let mut output = String::with_capacity(value.len());
    let mut space = false;
    for scalar in value.chars().filter(|ch| *ch != '\u{ad}') {
        if crate::html::page::ecma_space(scalar) {
            space = !output.is_empty();
        } else {
            if space {
                output.push(' ');
                space = false;
            }
            output.extend(scalar.to_lowercase().map(fold));
        }
    }
    output
}

const fn fold(value: char) -> char {
    if value == '\u{3c2}' {
        '\u{3c3}'
    } else {
        value
    }
}

pub(super) fn project<F: Fn() -> bool>(
    index: &SourceIndex,
    block: usize,
    bytes: Range<usize>,
    current: &F,
) -> Option<TextView> {
    let record = index.blocks.get(block)?;
    let mut output = TextView::default();
    let mut whitespace: Option<SourceRange> = None;
    let atoms = index.atoms(block)?;
    let start = atoms.partition_point(|atom| atom.text.end < bytes.start);
    for (ordinal, atom) in atoms.iter().enumerate().skip(start) {
        if !current() {
            return None;
        }
        if atom.text.start > bytes.end {
            break;
        }
        let base = Address {
            scope: record.scope,
            block: record.ordinal,
            atom: u32::try_from(ordinal).ok()?,
            byte: 0,
        };
        if atom.kind == AtomKind::Break
            && atom.text.start >= bytes.start
            && atom.text.start < bytes.end
        {
            space(
                &mut whitespace,
                SourceRange {
                    start: base,
                    end: Address { byte: 1, ..base },
                },
            );
        }
        let from = atom.text.start.max(bytes.start);
        let to = atom.text.end.min(bytes.end);
        if from >= to {
            continue;
        }
        let mut next_check = 0;
        for (offset, scalar) in index.text.get(from..to)?.char_indices() {
            if offset >= next_check {
                if !current() {
                    return None;
                }
                next_check = offset.saturating_add(256);
            }
            let offset = offset + from - atom.text.start;
            let range = SourceRange {
                start: Address {
                    byte: offset,
                    ..base
                },
                end: Address {
                    byte: offset + scalar.len_utf8(),
                    ..base
                },
            };
            if scalar == '\u{ad}' {
                continue;
            }
            if crate::html::page::ecma_space(scalar) {
                space(&mut whitespace, range);
                continue;
            }
            if let Some(range) = whitespace.take() {
                output.push(" ", range, false);
            }
            let mut buffer = [0_u8; 12];
            let mut len = 0;
            let mut scalars = 0;
            for lower in scalar.to_lowercase().map(fold) {
                len += lower.encode_utf8(&mut buffer[len..]).len();
                scalars += 1;
            }
            output.push(
                std::str::from_utf8(&buffer[..len]).ok()?,
                range,
                scalars == 1 && len == scalar.len_utf8(),
            );
        }
    }
    if let Some(range) = whitespace {
        output.push(" ", range, false);
    }
    Some(output)
}

const fn space(pending: &mut Option<SourceRange>, range: SourceRange) {
    if let Some(current) = pending {
        current.end = range.end;
    } else {
        *pending = Some(range);
    }
}
