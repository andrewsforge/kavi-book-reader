//! Overlapping literal matching, retaining each original source range once.

use super::{Hit, Session};
use crate::source::{Scope, SourceIndex};
use std::ops::Range;

pub(super) fn block<F: Fn() -> bool>(
    session: &mut Session,
    index: &SourceIndex,
    block: usize,
    current: &F,
) -> bool {
    let Some(segments) = segments(index, block, current) else {
        return false;
    };
    for bytes in segments {
        if !current() {
            return false;
        }
        let Some(view) = super::normalize::project(index, block, bytes, current) else {
            return current();
        };
        let boundaries: Vec<usize> = if session.whole {
            session
                .segmenter
                .segment_str(&view.text)
                .take_while(|_| current())
                .collect()
        } else {
            Vec::new()
        };
        let finder = memchr::memmem::Finder::new(session.query.as_bytes());
        let mut offset = 0;
        let mut previous = None;
        while offset < view.text.len() {
            if !current() {
                return false;
            }
            let end = offset
                .saturating_add(65_536)
                .saturating_add(session.query.len())
                .min(view.text.len());
            let Some(found) = finder.find(&view.text.as_bytes()[offset..end]) else {
                if end == view.text.len() {
                    break;
                }
                offset = end - session.query.len() + 1;
                while !view.text.is_char_boundary(offset) {
                    offset += 1;
                }
                continue;
            };
            let from = offset + found;
            let to = from + session.query.len();
            let range = view
                .source_range(from..to)
                .filter(|range| previous != Some(*range));
            if let Some(range) = range.filter(|_| {
                !session.whole
                    || (boundaries.binary_search(&from).is_ok()
                        && boundaries.binary_search(&to).is_ok())
            }) {
                if let (Some(start), Some(end)) =
                    (index.text_offset(range.start), index.text_offset(range.end))
                {
                    session.hits.push(Hit {
                        range,
                        block,
                        bytes: start..end,
                    });
                    previous = Some(range);
                }
            }
            let Some(scalar) = view.text[from..].chars().next() else {
                break;
            };
            offset = from + scalar.len_utf8();
            if offset >= view.text.len() {
                break;
            }
        }
    }
    current()
}

fn segments<F: Fn() -> bool>(
    index: &SourceIndex,
    block: usize,
    current: &F,
) -> Option<Vec<Range<usize>>> {
    let record = &index.blocks[block];
    if matches!(record.scope, Scope::Note(_)) {
        return Some(vec![record.text.clone()]);
    }
    let first = index
        .runs
        .partition_point(|run| run.text.end <= record.text.start);
    let mut output: Vec<Range<usize>> = Vec::new();
    let mut previous = None;
    for run in &index.runs[first..] {
        if !current() {
            return None;
        }
        if run.text.start >= record.text.end {
            break;
        }
        let mut parent = run.parent;
        loop {
            let element = &index.elements[parent];
            if parent == record.element
                || matches!(
                    element.tag.as_str(),
                    "p" | "li"
                        | "dd"
                        | "dt"
                        | "pre"
                        | "blockquote"
                        | "h1"
                        | "h2"
                        | "h3"
                        | "h4"
                        | "h5"
                        | "h6"
                        | "td"
                        | "th"
                )
            {
                break;
            }
            let Some(next) = element.parent else {
                break;
            };
            parent = next;
        }
        if previous == Some(parent) {
            if let Some(last) = output.last_mut() {
                last.end = run.text.end;
            }
        } else {
            output.push(run.text.clone());
            previous = Some(parent);
        }
    }
    Some(output)
}
