//! The prepared page window: the current spread and its two neighbours.

use super::ReadyPage;
use std::ops::Range;

/// Ready HTML for the previous, current and next spread only.
///
/// That is at most six distinct pages in two-column mode and three in
/// one-column mode. Moving the window drops the pages it no longer covers,
/// with their source maps.
pub struct Window {
    columns: usize,
    pages: Vec<ReadyPage>,
}

impl Window {
    /// Start an empty window for one or two columns.
    ///
    /// # Errors
    /// Rejects a column count other than one or two.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn new(columns: usize) -> Result<Self, &'static str> {
        if !(1..=2).contains(&columns) {
            return Err("A spread has one or two columns");
        }
        Ok(Self {
            columns,
            pages: Vec::new(),
        })
    }

    /// Page indices covered for the spread starting at `start`, clipped to a
    /// known page count.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    #[must_use]
    pub fn covered(&self, start: usize, count: Option<usize>) -> Range<usize> {
        let end = start.saturating_add(2 * self.columns);
        start.saturating_sub(self.columns)..count.map_or(end, |count| end.min(count))
    }

    /// Move the window to the spread starting at `start`, releasing uncovered
    /// pages, and return the covered indices that still need ready HTML.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn move_to(&mut self, start: usize, count: Option<usize>) -> Vec<usize> {
        let covered = self.covered(start, count);
        #[cfg(all(debug_assertions, feature = "trace_logs"))]
        let before = self.pages.len();
        self.pages.retain(|page| covered.contains(&page.index));
        #[cfg(all(debug_assertions, feature = "trace_logs"))]
        tracing::trace!(
            start,
            released = before - self.pages.len(),
            kept = self.pages.len(),
            "Page window moved"
        );
        covered
            .filter(|index| self.pages.iter().all(|page| page.index != *index))
            .collect()
    }

    /// Retain one ready page inside the window after [`Self::move_to`].
    ///
    /// # Errors
    /// Rejects a page outside the covered spreads or already present.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn insert(
        &mut self,
        start: usize,
        count: Option<usize>,
        page: ReadyPage,
    ) -> Result<(), &'static str> {
        if !self.covered(start, count).contains(&page.index)
            || self.pages.iter().any(|known| known.index == page.index)
        {
            return Err("Ready page outside the prepared window");
        }
        self.pages.push(page);
        Ok(())
    }

    /// Ready page by allocation index.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    #[must_use]
    pub fn page(&self, index: usize) -> Option<&ReadyPage> {
        self.pages.iter().find(|page| page.index == index)
    }

    /// Indices of the retained pages, in insertion order.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn indices(&self) -> impl Iterator<Item = usize> + '_ {
        self.pages.iter().map(|page| page.index)
    }
}
