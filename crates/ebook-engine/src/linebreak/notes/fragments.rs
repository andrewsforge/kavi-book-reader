//! Retained source lines and constant-time note-fragment geometry.

use super::Error;
use crate::linebreak::line::Line;
use crate::source::SourceRange;

/// One presentation identity within the owning allocator, retained through carry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Occurrence(pub(crate) usize);

/// Original source interval and legacy pixel window for a selected note slice.
#[derive(Clone, Copy, Debug)]
pub struct Fragment {
    /// Half-open range in the canonical note stream, including its marker.
    pub source: SourceRange,
    /// Vertical offset from the source note's first line.
    pub offset: f32,
    /// Height of exactly the selected lines and their box costs.
    pub height: f32,
}

/// Complete addressed layout of one encountered source note.
///
/// The source index and effective geometry must belong to the same revision.
/// Cumulative boundaries are built once; selecting any fragment is O(1).
#[derive(Clone, Debug)]
pub struct NoteLayout {
    /// Source note ordinal; presentation identity belongs to the allocator.
    note: u32,
    /// Finalized lines retaining runs, measured extents and source coverage.
    lines: Vec<Line>,
    boundaries: Vec<f32>,
}

impl NoteLayout {
    pub(super) fn new(note: u32, lines: Vec<Line>) -> Result<Self, Error> {
        let mut boundaries = Vec::with_capacity(lines.len() + 1);
        let mut total = 0.0;
        boundaries.push(total);
        for line in &lines {
            let height = line.before + line.height + line.after;
            if !height.is_finite() || height < 0.0 {
                return Err(Error::Geometry);
            }
            total += height;
            if !total.is_finite() {
                return Err(Error::Geometry);
            }
            boundaries.push(total);
        }
        Ok(Self {
            note,
            lines,
            boundaries,
        })
    }

    /// Retain finalized lines of one source note from any complete-unit metric mode.
    ///
    /// # Errors
    /// Rejects negative or non-finite line boxes.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(level = "trace", skip_all)
    )]
    pub fn from_lines(note: u32, lines: Vec<Line>) -> Result<Self, Error> {
        Self::new(note, lines)
    }

    /// Retained lines, for emitting a selected fragment.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(level = "trace", skip_all)
    )]
    #[must_use]
    pub fn lines(&self) -> &[Line] {
        &self.lines
    }

    crate::traceable_const! {
    /// Source note ordinal within the owning document.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(level = "trace", skip_all)
    )]
    #[must_use]
    pub fn note(&self) -> u32 {
        self.note
    }
    }

    /// Select source and pixel boundaries without summing earlier lines.
    /// Returns `None` for an empty or out-of-range interval.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(level = "trace", skip(self))
    )]
    #[must_use]
    pub fn fragment(&self, from: u32, to: u32) -> Option<Fragment> {
        if from >= to {
            return None;
        }
        let first = self.lines.get(from as usize)?;
        let last = self.lines.get(to as usize - 1)?;
        let offset = *self.boundaries.get(from as usize)?;
        Some(Fragment {
            source: SourceRange {
                start: first.source.start,
                end: last.source.end,
            },
            offset,
            height: self.boundaries.get(to as usize)? - offset,
        })
    }

    /// Allocator height of one line, including its box costs; `None` past the end.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(level = "trace", skip_all)
    )]
    #[must_use]
    pub fn line_height(&self, line: u32) -> Option<f32> {
        self.lines
            .get(line as usize)
            .map(|line| line.before + line.height + line.after)
    }
}
