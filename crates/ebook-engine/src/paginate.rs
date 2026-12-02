//! Splitting a vertical line flow into pages of a given height.
//!
//! One resumable allocator serves complete flows and progressively measured
//! blocks. It emits finalized addressed page records; the `{block, atom}` page
//! starts with the `u32::MAX` footer-only sentinel are only a legacy projection.

mod cursor;
mod page;

pub use cursor::Cursor;
pub use page::{Content, Fragment, NoteFrag, Page, PageState, Stop};

/// A line of the vertical flow — input of the splitter (output of the line-breaker).
#[derive(Clone, Copy, Debug, Default)]
pub struct Line {
    /// Line height, px.
    pub height: f32,
    /// Address of the line start in JS-contract terms: the block index…
    pub block: usize,
    /// …and the word-atom index within the block.
    pub atom: usize,
}

/// Split a line flow into pages of height `page_height` (px).
///
/// A lone line taller than the page stays on its own page so allocation always
/// advances. The lines run through the same allocator as measured flows.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
#[must_use]
pub fn paginate(lines: &[Line], page_height: f32) -> Vec<Page> {
    let address = |value: usize| u32::try_from(value).unwrap_or(u32::MAX);
    let flow = crate::linebreak::Flow {
        lines: lines
            .iter()
            .map(|line| crate::linebreak::FlowLine {
                height: line.height,
                block: address(line.block),
                atom: address(line.atom),
                flags: 0,
            })
            .collect(),
        blocks: lines
            .last()
            .map_or(0, |line| address(line.block).saturating_add(1)),
        ..crate::linebreak::Flow::default()
    };
    paginate_flow(&flow, page_height)
}

/// Allocate a complete flow using the same resumable page/footnote state.
///
/// Every note reference must have note lines, as `flow`, `flow_styled` and the
/// measured cursor guarantee. A hand-built flow violating that stops allocation at
/// the reference and returns only the pages finalized before it; drive [`Cursor`]
/// directly to observe [`Stop::MissingNote`] and [`PageState::Failed`].
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
#[must_use]
pub fn paginate_flow(flow: &crate::linebreak::Flow, page_height: f32) -> Vec<Page> {
    let mut cursor = Cursor::new(page_height);
    // No owner can cancel a synchronous allocation.
    if let Err(stop) = cursor.advance(flow, true, || false) {
        #[cfg(all(debug_assertions, feature = "trace_logs"))]
        tracing::warn!(%stop, pages = cursor.pages.len(), "Synchronous allocation stopped early");
        #[cfg(not(all(debug_assertions, feature = "trace_logs")))]
        let _ = stop;
    }
    cursor.pages
}

/// Legacy page starts `{block, atom}` projected from finalized pages.
///
/// A footer-only page inside the book starts at the next body line; after the
/// last body line it is `(u32::MAX, 0)`, the sentinel reserved for this projection.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
#[must_use]
pub fn page_starts(flow: &crate::linebreak::Flow, pages: &[Page]) -> Vec<(u32, u32)> {
    pages
        .iter()
        .map(|p| {
            flow.lines
                .get(p.first_line)
                .map_or((u32::MAX, 0), |l| (l.block, l.atom))
        })
        .collect()
}
