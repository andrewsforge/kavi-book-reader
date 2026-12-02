//! Shared token boundaries and reversible, on-demand text projections.

pub mod units;

use std::ops::Range;

use super::{Address, AtomKind, SourceIndex, SourceRange};

/// A contiguous projection span; unchanged/equal-width UTF-8 runs map affinely.
#[derive(Clone, Debug)]
pub struct TextSpan {
    /// Half-open UTF-8 byte range in the projected string.
    pub output: Range<usize>,
    /// Corresponding original source interval.
    pub source: SourceRange,
    /// Whether offsets within this span preserve byte distances.
    pub linear: bool,
}

/// A derived string and compact span map, never retained per character.
#[derive(Clone, Debug, Default)]
pub struct TextView {
    /// Case-preserving restore text, or search-normalized text.
    pub text: String,
    /// Contiguous output coverage with original source boundaries.
    pub spans: Vec<TextSpan>,
}

impl TextView {
    /// Map a nonempty UTF-8 range back to the original source, including the
    /// complete source scalar for case expansions and collapsed whitespace.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    #[must_use]
    pub fn source_range(&self, range: Range<usize>) -> Option<SourceRange> {
        if range.start >= range.end
            || !self.text.is_char_boundary(range.start)
            || !self.text.is_char_boundary(range.end)
        {
            return None;
        }
        let first = self.spans.get(
            self.spans
                .partition_point(|span| span.output.end <= range.start),
        )?;
        let last = self.spans.get(
            self.spans
                .partition_point(|span| span.output.end < range.end),
        )?;
        let mut start = first.source.start;
        let mut end = last.source.end;
        if first.linear {
            start.byte += range.start - first.output.start;
        }
        if last.linear {
            end.byte -= last.output.end - range.end;
        }
        Some(SourceRange { start, end })
    }

    pub(crate) fn push(&mut self, text: &str, source: SourceRange, linear: bool) {
        let start = self.text.len();
        self.text.push_str(text);
        if let Some(last) = self.spans.last_mut() {
            if linear && last.linear && last.source.end == source.start {
                last.output.end = self.text.len();
                last.source.end = source.end;
                return;
            }
        }
        self.spans.push(TextSpan {
            output: start..self.text.len(),
            source,
            linear,
        });
    }
}

/// Case-preserving, trimmed text view of one source block.
///
/// Break atoms add no text; soft hyphens remain unchanged. `block` indexes
/// [`SourceIndex::blocks`]; an invalid index returns `None`. Page anchors must
/// concatenate addressed raw text from [`SourceIndex::text`] before collapsing
/// and trimming once; concatenating these trimmed block views loses edge spaces.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
#[must_use]
pub fn restore(index: &SourceIndex, block: usize) -> Option<TextView> {
    project(index, block, false)
}

/// Derive a trimmed, search-normalized text view of one block on demand.
///
/// Collapse whitespace, remove soft hyphens, lowercase Unicode scalars and
/// fold final sigma. Break atoms contribute a space. This is not a search
/// corpus or matcher: consumers retain paragraph/cell boundaries from elements
/// rather than allowing matches across them. `block` indexes
/// [`SourceIndex::blocks`]; an invalid index returns `None`.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
#[must_use]
pub fn search(index: &SourceIndex, block: usize) -> Option<TextView> {
    project(index, block, true)
}

fn project(index: &SourceIndex, block_index: usize, search: bool) -> Option<TextView> {
    let block = index.blocks.get(block_index)?;
    let mut view = TextView::default();
    let mut whitespace: Option<SourceRange> = None;
    for (ordinal, atom) in index.atoms(block_index)?.iter().enumerate() {
        let base = Address {
            scope: block.scope,
            block: block.ordinal,
            atom: u32::try_from(ordinal).expect("Source atom exceeds u32"),
            byte: 0,
        };
        let text = &index.text[atom.text.clone()];
        if search && atom.kind == AtomKind::Break {
            let range = SourceRange {
                start: base,
                end: Address { byte: 1, ..base },
            };
            if let Some(space) = &mut whitespace {
                space.end = range.end;
            } else {
                whitespace = Some(range);
            }
        }
        for (offset, ch) in text.char_indices() {
            let source = SourceRange {
                start: Address {
                    byte: offset,
                    ..base
                },
                end: Address {
                    byte: offset + ch.len_utf8(),
                    ..base
                },
            };
            if search && ch == '\u{ad}' {
                continue;
            }
            // ECMAScript \s, preserving the existing history/search contract.
            if matches!(ch, '\u{9}'..='\u{d}' | ' ' | '\u{a0}' | '\u{1680}'
                | '\u{2000}'..='\u{200a}' | '\u{2028}' | '\u{2029}' | '\u{202f}'
                | '\u{205f}' | '\u{3000}' | '\u{feff}')
            {
                if let Some(space) = &mut whitespace {
                    space.end = source.end;
                } else {
                    whitespace = Some(source);
                }
                continue;
            }
            if let Some(space) = whitespace.take() {
                if !view.text.is_empty() {
                    view.push(" ", space, false);
                }
            }
            let mut buffer = [0; 4];
            if search {
                let mut folded = [0u8; 12];
                let mut len = 0;
                for lower in ch.to_lowercase() {
                    let lower = if lower == '\u{3c2}' { '\u{3c3}' } else { lower };
                    len += lower.encode_utf8(&mut folded[len..]).len();
                }
                let value =
                    std::str::from_utf8(&folded[..len]).expect("Unicode lowercase is UTF-8");
                view.push(
                    value,
                    source,
                    len == ch.len_utf8() && ch.to_lowercase().count() == 1,
                );
            } else {
                view.push(ch.encode_utf8(&mut buffer), source, true);
            }
        }
    }
    Some(view)
}

pub(crate) const SP_NONE: u8 = 0;
pub(crate) const SP_BREAK: u8 = 1;
pub(crate) const SP_STICKY: u8 = 2;
pub(crate) const SP_PRESERVED: u8 = 3;

/// Existing whitespace codes shared by source atoms and the line generator.
pub(crate) fn space_kind(piece: &str) -> u8 {
    if !piece.chars().all(char::is_whitespace) {
        return SP_NONE;
    }
    if piece.chars().all(|c| matches!(c, ' ' | '\t' | '\n' | '\r')) {
        SP_BREAK
    } else if piece.chars().all(|c| matches!(c, '\u{a0}' | '\u{202f}')) {
        SP_STICKY
    } else {
        SP_PRESERVED
    }
}

/// Existing legal cuts after a hyphen with alphanumeric neighbors.
pub(crate) fn hyphen_split(s: &str) -> impl Iterator<Item = &str> + '_ {
    let mut rest = s;
    std::iter::from_fn(move || {
        if rest.is_empty() {
            return None;
        }
        let mut prev_alnum = false;
        let mut it = rest.char_indices().peekable();
        while let Some((i, c)) = it.next() {
            if c == '-' && prev_alnum && it.peek().is_some_and(|(_, next)| next.is_alphanumeric()) {
                let (head, tail) = rest.split_at(i + 1);
                rest = tail;
                return Some(head);
            }
            prev_alnum = c.is_alphanumeric();
        }
        let out = rest;
        rest = "";
        Some(out)
    })
}

/// Word/Unicode-whitespace runs shared with the existing line generator.
pub(crate) fn split_keep_spaces(t: &str) -> impl Iterator<Item = &str> {
    let mut rest = t;
    std::iter::from_fn(move || {
        if rest.is_empty() {
            return None;
        }
        let first_ws = rest.chars().next().is_some_and(char::is_whitespace);
        let end = rest
            .char_indices()
            .find(|(_, c)| c.is_whitespace() != first_ws)
            .map_or(rest.len(), |(i, _)| i);
        let (piece, tail) = rest.split_at(end);
        rest = tail;
        Some(piece)
    })
}
