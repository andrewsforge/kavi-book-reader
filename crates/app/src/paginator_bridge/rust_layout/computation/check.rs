//! Debug check of progressive allocation: the pages of one revision, paused at
//! every measurement, against an uninterrupted allocation of the completed flow
//! and one that is cancelled at every page transition and resumed.

use ebook_engine::linebreak::Flow;
use ebook_engine::paginate::Page;

/// Debug check against the progressive pages of the same revision, which were
/// paused at every measurement: one uninterrupted allocation of the completed flow,
/// and one that cancels every page transition once and resumes the same cursor,
/// must both reach verified EOF with identical pages.
pub(super) fn trace_uninterrupted(flow: &Flow, height: f32, pages: &[Page]) {
    use ebook_engine::paginate::{Content, Cursor, PageState, Stop};
    let mut whole = Cursor::new(height);
    let stopped = whole.advance(flow, true, || false);
    let checks = std::cell::Cell::new(0_u32);
    let mut resumed = Cursor::new(height);
    let mut cancelled = 0_u32;
    let resumed_stop = loop {
        // Odd checks cancel; the retried transition then proceeds on the next check.
        match resumed.advance(flow, true, || {
            checks.set(checks.get() + 1);
            checks.get() % 2 == 1
        }) {
            Err(Stop::Cancelled) => cancelled += 1,
            result => break result,
        }
    };
    let first_difference = whole
        .pages()
        .iter()
        .zip(pages)
        .position(|(left, right)| left != right);
    tracing::trace!(
        identical = whole.pages() == pages,
        stopped = ?stopped,
        uninterrupted = whole.pages().len(),
        progressive = pages.len(),
        first_difference,
        resumed_identical = resumed.pages() == pages,
        resumed_end = matches!(resumed.page(resumed.pages().len()), PageState::End),
        resumed_stop = ?resumed_stop,
        cancelled_transitions = cancelled,
        lines = flow.lines.len(),
        tables = pages
            .iter()
            .flat_map(|page| &page.body)
            .filter(|fragment| matches!(fragment.content, Content::Table { .. }))
            .count(),
        objects = pages
            .iter()
            .flat_map(|page| &page.body)
            .filter(|fragment| fragment.content == Content::Object)
            .count(),
        occurrences = pages
            .iter()
            .flat_map(|page| &page.notes)
            .filter(|fragment| fragment.line_from == 0)
            .count(),
        footer_only = pages.iter().filter(|page| page.body.is_empty()).count(),
        "Uninterrupted allocation comparison"
    );
}
