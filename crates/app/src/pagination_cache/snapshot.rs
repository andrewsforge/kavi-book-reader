//! Numeric proof of a complete allocation. Per-block line ends allow binary
//! seeking without serializing source text, rendered HTML or a live cursor.

pub mod residual;

use ebook_engine::linebreak::{line::Line, Flow};
use ebook_engine::paginate::Page;
use ebook_engine::source::{Address, Scope};
use std::hash::{Hash as _, Hasher as _};
use std::ops::Range;

/// Source-addressed reconstruction data from a single completed allocation.
#[derive(Default, serde::Serialize, serde::Deserialize)]
pub struct Recipe {
    /// Exclusive flow-line end and local geometry witness for each body block.
    pub blocks: Vec<(usize, u64)>,
    /// Numeric witness of each encountered source note, including carried lines.
    pub notes: Vec<Option<u64>>,
    /// The actual measured overhead shared by all nonempty footers.
    pub footer: u32,
}

impl Recipe {
    /// Check consecutive block coverage and note references before using any range.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn valid(&self, pages: &[Page]) -> bool {
        let Ok(body) = u32::try_from(self.blocks.len()) else {
            return false;
        };
        let eof = Address {
            scope: Scope::Body,
            block: body,
            atom: 0,
            byte: 0,
        };
        let footer = f32::from_bits(self.footer);
        body > 0
            && footer.is_finite()
            && footer >= 0.0
            && self.blocks.windows(2).all(|pair| pair[0].0 <= pair[1].0)
            && self.blocks.last().map(|block| block.0) == pages.last().map(|page| page.last_line)
            && pages.last().is_some_and(|page| page.source.end == eof)
            && pages
                .windows(2)
                .all(|pair| pair[0].source.end == pair[1].source.start)
            && pages.iter().all(|page| {
                page.source.start.scope == Scope::Body
                    && page.source.end <= eof
                    && page.body.iter().all(|part| {
                        part.first_line < part.last_line && part.source.start.scope == Scope::Body
                    })
                    && page.notes.iter().all(|note| {
                        note.line_from < note.line_to
                            && self
                                .notes
                                .get(note.note as usize)
                                .is_some_and(Option::is_some)
                            && note.source.is_some_and(|range| {
                                range.start.scope == Scope::Note(note.note)
                                    && range.start.block == 0
                                    && range.end.block == 0
                            })
                    })
            })
    }

    /// Return the half-open global line range of an existing body block.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn span(&self, block: usize) -> Option<Range<usize>> {
        let end = self.blocks.get(block)?.0;
        let first = block
            .checked_sub(1)
            .map_or(0, |previous| self.blocks[previous].0);
        Some(first..end)
    }

    /// Only blocks owning at least one of the selected global flow lines.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn intersect(&self, first: usize, end: usize) -> Range<usize> {
        if first >= end {
            return 0..0;
        }
        let start = self.blocks.partition_point(|block| block.0 <= first);
        let after = self.blocks.partition_point(|block| block.0 < end);
        start..after.saturating_add(1).min(self.blocks.len())
    }
}

/// These witnesses detect a local measurement disagreement even when the platform
/// reports an unchanged identity. Key and serialized bytes have a separate SHA-256 seal.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn block_witness(flow: &Flow, from: usize, references: usize) -> u64 {
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    for line in &flow.lines[from..] {
        (line.block, line.atom, line.height.to_bits(), line.flags).hash(&mut hash);
    }
    for &(at, note) in &flow.notes_at[references..] {
        ((at as usize).saturating_sub(from), note).hash(&mut hash);
    }
    hash.finish()
}

const fn point(address: Address) -> (u32, u32, usize) {
    (address.block, address.atom, address.byte)
}

/// Verify the source boundaries and actual shape of every line in one regenerated note.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn note_witness(lines: &[Line]) -> u64 {
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    for line in lines {
        (
            point(line.source.start),
            point(line.source.end),
            line.height.to_bits(),
            line.offset.to_bits(),
            line.before.to_bits(),
            line.after.to_bits(),
            line.ascent.map(f32::to_bits),
            line.descent.map(f32::to_bits),
        )
            .hash(&mut hash);
        for run in &line.runs {
            (run.unit, run.advance.to_bits(), run.spacing.to_bits()).hash(&mut hash);
        }
    }
    hash.finish()
}
