//! Addressed text lines shared by measured and compatibility metric modes.

pub(crate) mod greedy;

use crate::source::{Address, SourceRange};

/// One visible complete unit, with its original source coverage.
#[derive(Clone, Debug)]
pub struct Run {
    /// Index in the paragraph's supplied units, not a new source coordinate.
    pub unit: usize,
    /// Original half-open coverage of this unit.
    pub source: SourceRange,
    /// Measured advance before justification.
    pub advance: f32,
    /// Additional advance on an ordinary inter-word space only.
    pub spacing: f32,
}

/// A note reference owned by the line chosen after wrapping.
#[derive(Clone, Debug)]
pub struct NoteReference {
    /// Original marker boundary.
    pub address: Address,
    /// Existing source note ordinal.
    pub note: u32,
}

/// Finalized native text line; paragraph-final status is independent of page seams.
#[derive(Clone, Debug)]
pub struct Line {
    /// Full consumed source, including collapsed boundary spaces and explicit breaks.
    pub source: SourceRange,
    /// Visible units in logical source order; bidi presentation stays in the browser.
    pub runs: Vec<Run>,
    /// References on this line, never on the preceding wrapped line.
    pub notes: Vec<NoteReference>,
    /// Text advance before alignment and justification.
    pub advance: f32,
    /// Offset from the containing text box, including first-line indentation.
    pub offset: f32,
    /// Measured baseline extent above the baseline; absent in glyph-table compatibility mode.
    pub ascent: Option<f32>,
    /// Measured baseline extent below the baseline; absent in glyph-table compatibility mode.
    pub descent: Option<f32>,
    /// Line box height, excluding paragraph margins.
    pub height: f32,
    /// Paragraph box cost preceding this line for allocation, not an extra HTML spacer.
    /// The semantic paragraph context already renders its margin, border and padding.
    pub before: f32,
    /// Corresponding paragraph box cost after this line, counted once by allocation.
    pub after: f32,
    /// True only for the paragraph's last line.
    pub final_line: bool,
    /// True when an explicit source break ended the line.
    pub explicit_break: bool,
}
