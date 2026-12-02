//! Browser-measured geometry of image-bearing document terminals.

pub mod fit;

/// The layout role of a measured image-bearing terminal.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImageKind {
    /// Inline terminal, including an image-bearing note reference.
    Inline,
    /// A whole block image at its existing block/descendant address.
    Block,
}

/// Fitted image advance and vertical extents at a document address.
#[derive(Clone, Copy, Debug, serde::Deserialize)]
pub struct ImageGeometry {
    /// Distinguishes inline line extents from a block's occupied height.
    pub kind: ImageKind,
    /// Document note index, or `None` for main text.
    pub note: Option<u32>,
    /// Flattened body block index; zero inside a note's joined text.
    pub block: u32,
    /// Descendant atom index, excluding the note-number prefix in footers.
    pub atom: u32,
    /// Original semantic terminal, retained through measurement clones.
    pub element: usize,
    /// Canonical source coverage resolved by the captured source owner.
    /// Legacy note atom counters remain separate from this marker-inclusive range.
    #[serde(skip)]
    pub source: Option<crate::source::SourceRange>,
    /// Horizontal advance, including the terminal's horizontal margins.
    pub width: f32,
    /// Inline extent above the baseline, or the block's occupied height with margins.
    pub above: f32,
    /// Inline extent below the baseline; zero for a block measurement.
    pub below: f32,
}

pub(super) type ImageMap = std::collections::BTreeMap<(Option<u32>, u32, u32), ImageGeometry>;

/// Read a block's occupied height without admitting an unmeasured fallback.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) fn block_height(cx: &mut super::Ctx<'_>, atom: u32) -> f32 {
    if let Some(image) = cx
        .images
        .get(&(cx.note_scope, cx.block, atom))
        .filter(|image| image.kind == ImageKind::Block)
    {
        return image.above + image.below;
    }
    cx.missing_geometry = true;
    #[cfg(all(debug_assertions, feature = "trace_logs"))]
    tracing::trace!(note = ?cx.note_scope, block = cx.block, atom, "Missing block image geometry");
    0.0
}
