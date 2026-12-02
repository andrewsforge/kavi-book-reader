//! Addresses within one immutable, normalized source.

/// Independent body or note stream; note ordinals follow `Document::notes`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Scope {
    /// Flattened main document blocks.
    #[default]
    Body,
    /// One flattened semantic note paragraph, including its marker.
    ///
    /// Legacy note-height/image probes omit that marker. Their content-only
    /// atom counters must be translated before use as source coordinates.
    Note(u32),
}

/// A source boundary. Text offsets are UTF-8 bytes, never UTF-16 units.
///
/// An object without text has boundaries 0 (before) and 1 (after). An atom
/// ordinal equal to the block's atom count, with byte 0, denotes the block end.
/// Element/run ranges use the next atom's byte 0 as their exclusive end; text
/// projections may use the preceding atom's text length or object byte 1.
/// These equivalent boundaries need not have structurally equal addresses.
/// The body block count with atom/byte 0 denotes EOF, not a note-only page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Address {
    /// Body or note identity within the owning payload.
    pub scope: Scope,
    /// Flattened block ordinal (always zero inside a note).
    pub block: u32,
    /// Descendant atom ordinal within the block.
    pub atom: u32,
    /// Byte boundary within the atom's original text, or an object boundary.
    pub byte: usize,
}

/// Half-open source interval; both ends belong to the same source scope.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SourceRange {
    /// Inclusive boundary.
    pub start: Address,
    /// Exclusive boundary.
    pub end: Address,
}

/// Visitor boundary before a block's text has been atomized.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Point {
    pub scope: Scope,
    pub block: u32,
    pub segment: usize,
    pub byte: usize,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Span {
    pub start: Point,
    pub end: Point,
}
