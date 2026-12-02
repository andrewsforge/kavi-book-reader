//! The single greedy line-selection algorithm for both metric modes.

use super::super::atoms::{EMPTY_INLINE, INLINE_IMAGE, SP_BREAK, SP_NONE, SP_STICKY};

pub const BREAK: u8 = u8::MAX;

#[derive(Clone, Copy)]
pub struct Item {
    pub width: f32,
    pub kind: u8,
    pub join_previous: bool,
    pub note: Option<u32>,
    pub above: f32,
    pub below: f32,
}

pub struct Broken {
    pub start: usize,
    pub end: usize,
    pub runs: Vec<usize>,
    pub advance: f32,
    pub indent: f32,
    pub above: f32,
    pub below: f32,
    pub explicit: bool,
    pub last: bool,
}

/// Keep legal unit groups, including NBSP joins and marker-adjacent word pieces.
pub fn groups(items: &[Item], out: &mut Vec<f32>) {
    out.resize(items.len(), 0.0);
    for i in (0..items.len()).rev() {
        let item = items[i];
        out[i] = if matches!(item.kind, SP_NONE | EMPTY_INLINE | INLINE_IMAGE) {
            let mut width = item.width;
            if i + 1 < items.len() && items[i + 1].join_previous {
                width += out[i + 1];
            } else if i + 2 < items.len()
                && items[i + 1].kind == SP_STICKY
                && matches!(items[i + 2].kind, SP_NONE | EMPTY_INLINE | INLINE_IMAGE)
            {
                width += items[i + 1].width + out[i + 2];
            }
            width
        } else {
            0.0
        };
    }
}

#[derive(Default)]
pub struct Greedy {
    next: usize,
}

impl Greedy {
    pub(crate) fn next(
        &mut self,
        items: &[Item],
        groups: &[f32],
        width: f32,
        indent: f32,
    ) -> Option<Broken> {
        if self.next == items.len() {
            return None;
        }
        let start = self.next;
        let indent = if start == 0 { indent } else { 0.0 };
        let mut line = Broken {
            start,
            end: start,
            runs: Vec::new(),
            advance: 0.0,
            indent,
            above: 0.0,
            below: 0.0,
            explicit: false,
            last: false,
        };
        let mut space = None;
        let mut content = false;
        while self.next < items.len() {
            let i = self.next;
            let item = items[i];
            if item.kind == EMPTY_INLINE {
                self.next += 1;
                continue;
            }
            if item.kind == SP_BREAK {
                if content && space.is_none() {
                    space = Some(i);
                }
                self.next += 1;
                continue;
            }
            if item.kind == BREAK {
                self.next += 1;
                line.explicit = true;
                // A trailing break does not invent another text line.
                if items[self.next..]
                    .iter()
                    .all(|item| matches!(item.kind, EMPTY_INLINE | SP_BREAK))
                {
                    self.next = items.len();
                }
                break;
            }
            let pending = space.map_or(0.0, |i| items[i].width);
            let head = matches!(item.kind, SP_NONE | INLINE_IMAGE)
                && !item.join_previous
                && (i == 0 || items[i - 1].kind != SP_STICKY);
            if head && indent + line.advance + pending + groups[i] > width && content {
                break;
            }
            if let Some(i) = space.take() {
                line.runs.push(i);
                line.advance += items[i].width;
                line.above = line.above.max(items[i].above);
                line.below = line.below.max(items[i].below);
            }
            line.runs.push(i);
            line.advance += item.width;
            line.above = line.above.max(item.above);
            line.below = line.below.max(item.below);
            content = true;
            self.next += 1;
        }
        line.end = self.next;
        line.last = self.next == items.len();
        #[cfg(all(debug_assertions, feature = "trace_logs"))]
        if indent + line.advance > width {
            tracing::trace!(
                start,
                end = line.end,
                advance = line.advance,
                indent,
                width,
                "Oversized text token retained"
            );
        }
        Some(line)
    }
}
