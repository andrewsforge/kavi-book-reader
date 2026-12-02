//! Book navigation: mapping lines to pages, reading progress,
//! table of contents with page numbers. Analogous to `ldomxpointer`/navigation in crengine.

pub mod contents;
pub mod pages;
pub mod restore;

use std::cmp::Ordering;

use crate::paginate::Page;

/// A table-of-contents entry in terms of the line flow (the line-breaker's output).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TocAnchor {
    pub level: u8,
    pub title: String,
    /// Index of the line at which the section begins.
    pub line: usize,
}

/// A table-of-contents entry with a computed page number.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TocLine {
    pub level: u8,
    pub title: String,
    pub page: usize,
}

/// A navigator over a laid-out document and its pagination.
pub struct Locator<'a> {
    toc: &'a [TocAnchor],
    pages: &'a [Page],
}

impl<'a> Locator<'a> {
    #[must_use]
    pub const fn new(toc: &'a [TocAnchor], pages: &'a [Page]) -> Self {
        Self { toc, pages }
    }

    #[must_use]
    pub const fn page_count(&self) -> usize {
        self.pages.len()
    }

    /// Page number (0-based) on which line `line` is located.
    #[must_use]
    pub fn page_of_line(&self, line: usize) -> usize {
        self.pages
            .binary_search_by(|p| {
                if line < p.first_line {
                    Ordering::Greater
                } else if line >= p.last_line {
                    Ordering::Less
                } else {
                    Ordering::Equal
                }
            })
            .unwrap_or_else(|_| self.pages.len().saturating_sub(1))
    }

    /// Reading progress on page `page` — a fraction in the range `[0.0, 1.0]`.
    #[must_use]
    #[allow(
        clippy::cast_precision_loss,
        reason = "progress is an approximate f32 UI ratio by contract"
    )]
    pub fn progress(&self, page: usize) -> f32 {
        match self.pages.len() {
            0 | 1 => 1.0,
            n => (page as f32 / (n - 1) as f32).clamp(0.0, 1.0),
        }
    }

    /// Table of contents with page numbers.
    #[must_use]
    pub fn toc(&self) -> Vec<TocLine> {
        self.toc
            .iter()
            .map(|e| TocLine {
                level: e.level,
                title: e.title.clone(),
                page: self.page_of_line(e.line),
            })
            .collect()
    }
}
