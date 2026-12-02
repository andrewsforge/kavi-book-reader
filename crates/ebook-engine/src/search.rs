//! Language-independent Unicode literal search on the immutable source index.
//!
//! ICU4X dictionary word boundaries are fixed for all books, without a content
//! locale. Substring matching accepts every Unicode scalar sequence, including
//! Japanese and mixed scripts. Views are temporary per paragraph/cell; retained
//! results are original ranges, never copies of displayed note occurrences.

mod matches;
mod normalize;

use crate::source::{SourceIndex, SourceRange};
use icu_segmenter::{options::WordBreakInvariantOptions, WordSegmenter, WordSegmenterBorrowed};
use std::ops::Range;

/// Normalize a literal metadata query with the reader's existing Unicode rules.
/// Whitespace and soft hyphens follow the same policy; no language or query grammar is used.
#[must_use]
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn normalize_literal(value: &str) -> String {
    normalize::query(value)
}

/// One original source match, independent of its current presentation.
#[derive(Clone, Debug)]
pub struct Hit {
    /// Original, half-open scalar coverage.
    pub range: SourceRange,
    /// Owning index in `SourceIndex::blocks`.
    pub block: usize,
    /// Original UTF-8 byte interval in `SourceIndex::text`.
    pub bytes: Range<usize>,
}

/// Submitted query and resumable matching cursor; owned by one source session.
/// Memory is O(query + matches + the current block projection), not book copies.
pub struct Session {
    query: String,
    whole: bool,
    segmenter: WordSegmenterBorrowed<'static>,
    cursor: usize,
    hits: Vec<Hit>,
}

impl Session {
    /// Normalize a submitted query; whitespace-only input has no session.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    #[must_use]
    pub fn new(query: &str, whole: bool) -> Option<Self> {
        let query = normalize::query(query);
        if query.is_empty() {
            return None;
        }
        Some(Self {
            query,
            whole,
            segmenter: WordSegmenter::new_dictionary(WordBreakInvariantOptions::default()),
            cursor: 0,
            hits: Vec::new(),
        })
    }

    /// Process at most `blocks` source blocks after a submitted work request.
    /// `true` means EOF. The owner cancels by dropping the session between
    /// bounded batches; layout changes do not reset this source cursor.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn advance<F: Fn() -> bool>(
        &mut self,
        index: &SourceIndex,
        blocks: usize,
        current: &F,
    ) -> bool {
        let until = self.cursor.saturating_add(blocks).min(index.blocks.len());
        while self.cursor < until {
            if !current() || !matches::block(self, index, self.cursor, current) {
                return false;
            }
            self.cursor += 1;
        }
        self.cursor == index.blocks.len()
    }

    /// Source-ordered matches; repeated note displays do not duplicate entries.
    /// Original byte offsets and block ordinals are nondecreasing. Body blocks
    /// precede notes in the semantic appendix's order; placement never mutates
    /// this sequence. Consumers may binary-search original bytes or block IDs.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    #[must_use]
    pub fn hits(&self) -> &[Hit] {
        &self.hits
    }
}
