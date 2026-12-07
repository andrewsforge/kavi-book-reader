//! Resumable allocation of the existing line flow, including carried footnotes.

use std::collections::VecDeque;

use super::page::{Content, Fragment, NoteFrag, Page, PageState, Stop};
use crate::linebreak::notes::Occurrence;
use crate::linebreak::{Flow, AVOID_INSIDE, BREAK_AFTER, BREAK_BEFORE};
use crate::source::{Address, Scope, SourceRange};

/// Allocation state retained while another measured block is being appended.
/// Completed pages never change; the last available line is lookahead until EOF.
pub struct Cursor {
    height: f32,
    next: usize,
    next_reference: usize,
    start: usize,
    used: f32,
    foot: f32,
    body: Vec<Fragment>,
    fragments: Vec<NoteFrag>,
    top: f32,
    y: f32,
    pending: VecDeque<(u32, u32, Occurrence)>,
    pub(super) pages: Vec<Page>,
    /// Line whose break decision was applied before a cancellation left it unplaced.
    entered: Option<usize>,
    /// A close at `next` is owed after the placed line.
    owed: bool,
    finished: bool,
    failed: bool,
}

impl Cursor {
    crate::traceable_const! {
    /// Start allocation for one measured column height.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    #[must_use]
    pub fn new(height: f32) -> Self {
        Self {
            height,
            next: 0,
            next_reference: 0,
            start: 0,
            used: 0.0,
            foot: 0.0,
            body: Vec::new(),
            fragments: Vec::new(),
            top: 0.0,
            y: 0.0,
            pending: VecDeque::new(),
            pages: Vec::new(),
            entered: None,
            owed: false,
            finished: false,
            failed: false,
        }
    }
    }

    /// Adopt an already authenticated, structurally checked EOF allocation. This cursor
    /// can answer presentation queries, but can never append or reallocate these pages.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    #[must_use]
    pub fn from_completed(height: f32, pages: Vec<Page>) -> Self {
        Self {
            pages,
            finished: true,
            ..Self::new(height)
        }
    }

    /// Pages whose body boundary and footer allocation are final.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    #[must_use]
    pub fn pages(&self) -> &[Page] {
        &self.pages
    }

    /// Distinguish a finalized page from pending input, verified EOF and failure.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip(self))
    )]
    #[must_use]
    pub fn page(&self, index: usize) -> PageState<'_> {
        let unavailable = if self.failed {
            PageState::Failed
        } else if self.finished {
            PageState::End
        } else {
            PageState::Pending
        };
        self.pages.get(index).map_or(unavailable, PageState::Ready)
    }

    /// Continue the same allocation after complete blocks and their notes arrive.
    /// `eof` permits consuming the final line and draining the final note tail.
    /// Consumed lines are never allocated again; `cancelled` is checked before
    /// every page transition and leaves the state resumable.
    ///
    /// # Errors
    /// Returns [`Stop::Cancelled`] when the owner cancelled, or
    /// [`Stop::MissingNote`] (terminal) for a reference without note lines.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn advance(
        &mut self,
        flow: &Flow,
        eof: bool,
        cancelled: impl Fn() -> bool,
    ) -> Result<(), Stop> {
        if self.failed {
            return Err(Stop::MissingNote);
        }
        if self.finished || flow.lines.is_empty() {
            self.finished |= eof;
            return Ok(());
        }
        if self.owed {
            if cancelled() {
                return Err(Stop::Cancelled);
            }
            self.owed = false;
            self.close(flow, self.next);
        }
        let end = if eof {
            flow.lines.len()
        } else {
            flow.lines.len() - 1
        };
        while self.next < end {
            let i = self.next;
            let line = &flow.lines[i];
            let table = flow.table_lines.get(&i).copied();
            let height = self.open(flow, i, &cancelled)?;
            #[cfg(all(debug_assertions, feature = "trace_logs"))]
            if table.is_some() && height > line.height {
                tracing::trace!(
                    page = self.pages.len() + 1,
                    block = line.block,
                    atom = line.atom,
                    height,
                    "table fragment entry"
                );
            }
            let content = match table {
                Some(entry) => Content::Table {
                    block: entry.table.0,
                    atom: entry.table.1,
                    repeat: entry.repeat > 0.0,
                },
                None if flow.objects.contains(&i) => Content::Object,
                None => Content::Text,
            };
            self.place(flow, i, content, height);
            self.enqueue(flow, i)?;
            self.next += 1;
            // One close is owed after the line when its notes do not fit or it forces a break.
            if (!self.drain(flow) || line.flags & BREAK_AFTER != 0) && self.next < flow.lines.len()
            {
                self.owed = true;
                if cancelled() {
                    return Err(Stop::Cancelled);
                }
                self.owed = false;
                self.close(flow, self.next);
            }
        }
        if eof {
            loop {
                if cancelled() {
                    return Err(Stop::Cancelled);
                }
                self.close(flow, flow.lines.len());
                if self.fragments.is_empty() && self.pending.is_empty() {
                    break;
                }
            }
            self.finished = true;
            #[cfg(all(debug_assertions, feature = "trace_logs"))]
            tracing::trace!(
                lines = self.next,
                pages = self.pages.len(),
                "Allocation reached verified EOF"
            );
        }
        Ok(())
    }

    /// Close pages before line `i` as its break flags, size and footer carry require.
    /// A cancellation leaves the line unplaced; resuming the same line skips its
    /// already applied break decision and continues only the footer carry.
    fn open(&mut self, flow: &Flow, i: usize, cancelled: &impl Fn() -> bool) -> Result<f32, Stop> {
        let line = &flow.lines[i];
        if self.entered != Some(i) {
            let force_before = line.flags & BREAK_BEFORE != 0;
            let avoid_pull = line.flags & AVOID_INSIDE != 0
                && (i == 0 || flow.lines[i - 1].block != line.block)
                && {
                    let height: f32 = flow.lines[i..]
                        .iter()
                        .take_while(|next| {
                            next.block == line.block && next.flags & AVOID_INSIDE != 0
                        })
                        .map(|next| next.height)
                        .sum();
                    self.used + height + Self::foot_block(flow, self.foot) > self.height
                        && height <= self.height
                };
            let fits = !force_before
                && !avoid_pull
                && self.used + self.line_cost(flow, i) + Self::foot_block(flow, self.foot)
                    <= self.height;
            if !fits && (i > self.start || !self.fragments.is_empty()) {
                if cancelled() {
                    return Err(Stop::Cancelled);
                }
                #[cfg(all(debug_assertions, feature = "trace_logs"))]
                tracing::trace!(
                    page = self.pages.len() + 1,
                    line = i,
                    block = line.block,
                    atom = line.atom,
                    footer_fragments = self.fragments.len(),
                    "page continues at descendant text address"
                );
                self.close(flow, i);
            }
            self.entered = Some(i);
        }
        // After a close, the carried footer alone may still leave no room for the line.
        let height = self.line_cost(flow, i);
        while self.used + height + Self::foot_block(flow, self.foot) > self.height
            && !self.fragments.is_empty()
        {
            if cancelled() {
                return Err(Stop::Cancelled);
            }
            self.close(flow, i);
        }
        Ok(height)
    }

    /// Line height plus the table decoration charged when it starts a table fragment.
    fn line_cost(&self, flow: &Flow, i: usize) -> f32 {
        let previous = i
            .checked_sub(1)
            .filter(|_| i > self.start)
            .and_then(|previous| flow.table_lines.get(&previous))
            .map(|entry| entry.table);
        flow.lines[i].height
            + flow
                .table_lines
                .get(&i)
                .map_or(0.0, |entry| entry.extra(previous))
    }

    /// Queue the notes first referenced by line `i` that are not already presented.
    fn enqueue(&mut self, flow: &Flow, i: usize) -> Result<(), Stop> {
        let li = u32::try_from(i).unwrap_or(u32::MAX);
        while self.next_reference < flow.notes_at.len()
            && flow.notes_at[self.next_reference].0 <= li
        {
            let (owner, note) = flow.notes_at[self.next_reference];
            self.next_reference += 1;
            if owner == li
                && !self.fragments.iter().any(|fragment| fragment.note == note)
                && !self.pending.iter().any(|(queued, _, _)| *queued == note)
            {
                if !has_note(flow, note) {
                    self.failed = true;
                    #[cfg(all(debug_assertions, feature = "trace_logs"))]
                    tracing::trace!(note, line = i, "Referenced note has no allocated lines");
                    return Err(Stop::MissingNote);
                }
                self.pending
                    .push_back((note, 0, Occurrence(self.next_reference - 1)));
            }
        }
        Ok(())
    }

    fn foot_block(flow: &Flow, foot: f32) -> f32 {
        if foot > 0.0 {
            flow.footer_overhead + foot
        } else {
            0.0
        }
    }

    /// Charge one line to the open page and extend or start its body fragment.
    fn place(&mut self, flow: &Flow, line: usize, content: Content, height: f32) {
        let end = address(flow, line + 1);
        match self.body.last_mut() {
            Some(fragment)
                if fragment.last_line == line
                    && match (fragment.content, content) {
                        (Content::Text, Content::Text) => true,
                        (
                            Content::Table { block, atom, .. },
                            Content::Table {
                                block: next_block,
                                atom: next_atom,
                                ..
                            },
                        ) => block == next_block && atom == next_atom,
                        _ => false,
                    } =>
            {
                fragment.last_line = line + 1;
                fragment.source.end = end;
                fragment.height += height;
            }
            _ => self.body.push(Fragment {
                content,
                first_line: line,
                last_line: line + 1,
                source: SourceRange {
                    start: address(flow, line),
                    end,
                },
                height,
            }),
        }
        self.used += height;
        self.y += height;
    }

    fn drain(&mut self, flow: &Flow) -> bool {
        while let Some(&(note, from, occurrence)) = self.pending.front() {
            let mut to = from;
            while let Some(height) = note_line(flow, note, to) {
                if self.used + Self::foot_block(flow, self.foot + height) > self.height {
                    if self.used == 0.0 && self.foot == 0.0 {
                        self.foot = height;
                        to += 1;
                        #[cfg(all(debug_assertions, feature = "trace_logs"))]
                        tracing::trace!(
                            note,
                            line = from,
                            height,
                            "Oversized footnote line advances on an empty page"
                        );
                    }
                    break;
                }
                self.foot += height;
                to += 1;
            }
            if to > from {
                self.fragments.push(NoteFrag {
                    note,
                    occurrence,
                    line_from: from,
                    line_to: to,
                    source: flow
                        .note_layouts
                        .get(note as usize)
                        .and_then(Option::as_ref)
                        .and_then(|layout| layout.fragment(from, to))
                        .map(|fragment| fragment.source),
                });
            }
            if note_line(flow, note, to).is_some() {
                if let Some(front) = self.pending.front_mut() {
                    front.1 = to;
                }
                return false;
            }
            self.pending.pop_front();
        }
        true
    }

    fn close(&mut self, flow: &Flow, end: usize) {
        #[cfg(all(debug_assertions, feature = "trace_logs"))]
        tracing::trace!(
            page = self.pages.len() + 1,
            first_line = self.start,
            last_line = end,
            used_px = self.used,
            page_h = self.height,
            slack_px = self.height - self.used,
            "close_page"
        );
        let body = std::mem::take(&mut self.body);
        let source = if let (Some(first), Some(last)) = (body.first(), body.last()) {
            SourceRange {
                start: first.source.start,
                end: last.source.end,
            }
        } else {
            let at = address(flow, end);
            SourceRange { start: at, end: at }
        };
        let page = Page {
            index: self.pages.len(),
            first_line: self.start,
            last_line: end,
            top: self.top,
            height: self.used,
            source,
            body,
            notes: std::mem::take(&mut self.fragments),
        };
        #[cfg(all(debug_assertions, feature = "trace_logs"))]
        tracing::trace!(
            index = page.index,
            source = ?page.source,
            body = ?page.body,
            notes = ?page.notes,
            "Addressed page finalized"
        );
        self.pages.push(page);
        self.start = end;
        self.top = self.y;
        self.used = 0.0;
        self.foot = 0.0;
        self.drain(flow);
    }
}

/// Canonical body address of a flow line start; past the last line, the body EOF.
fn address(flow: &Flow, line: usize) -> Address {
    flow.lines.get(line).map_or(
        Address {
            scope: Scope::Body,
            block: flow.blocks,
            atom: 0,
            byte: 0,
        },
        |line| Address {
            scope: Scope::Body,
            block: line.block,
            atom: line.atom,
            byte: 0,
        },
    )
}

/// Whether the flow holds a retained layout or synchronous heights for a note.
fn has_note(flow: &Flow, note: u32) -> bool {
    flow.note_layouts
        .get(note as usize)
        .is_some_and(Option::is_some)
        || flow.note_lines.get(note as usize).is_some()
}

/// Allocator height of one note line, from its retained layout when present.
fn note_line(flow: &Flow, note: u32, line: u32) -> Option<f32> {
    match flow
        .note_layouts
        .get(note as usize)
        .and_then(Option::as_ref)
    {
        Some(layout) => layout.line_height(line),
        None => flow
            .note_lines
            .get(note as usize)?
            .get(line as usize)
            .copied(),
    }
}
