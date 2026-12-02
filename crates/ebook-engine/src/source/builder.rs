//! Semantic visitor events, without a second document traversal.

use std::borrow::Cow;
use std::sync::OnceLock;

use super::address::{Point, Span};
use super::index::{AtomKind, Element, Link, Segment, SourceBlock, SourceIndex, TextRun};
use super::Scope;
use crate::dom::LinkKind;

struct Frame {
    element: usize,
    children: u32,
    block_root: bool,
    atomic: bool,
    skip_lf: bool,
    text_start: usize,
    segment_start: usize,
}

/// Indexing state used only by the semantic visitor.
#[derive(Default)]
pub struct Builder {
    index: SourceIndex,
    stack: Vec<Frame>,
    scope: Scope,
    body_blocks: u32,
    block: Option<usize>,
    opaque: Option<usize>,
    pending: Option<usize>,
}

/// Whether an element is split with its content, like the reader's atomizable blocks.
pub fn atomizable(tag: &str, classes: &str) -> bool {
    matches!(
        tag,
        "p" | "li"
            | "dd"
            | "dt"
            | "pre"
            | "blockquote"
            | "table"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
    ) || classes
        .split_ascii_whitespace()
        .any(|c| matches!(c, "poem" | "epigraph"))
}

impl Builder {
    pub(crate) fn table_cell(&mut self, colspan: u32, rowspan: u32, align: Option<&'static str>) {
        let [.., table, row, cell] = self.stack.as_slice() else {
            return;
        };
        self.index.table_cells.push(super::index::TableCell {
            element: cell.element,
            row: row.element,
            table: table.element,
            colspan: u16::try_from(colspan.clamp(1, 1000)).unwrap_or(1000),
            rowspan: u16::try_from(rowspan.clamp(1, 65534)).unwrap_or(65534),
            align,
        });
    }

    pub(crate) fn scope(&mut self, scope: Scope) {
        self.flush();
        self.scope = scope;
    }

    fn position(&self) -> Point {
        Point {
            scope: self.scope,
            block: self
                .block
                .map_or(self.body_blocks, |i| self.index.blocks[i].ordinal),
            segment: self.index.segments.len(),
            byte: self
                .opaque
                .map_or(0, |i| self.index.text.len() - self.stack[i].text_start),
        }
    }

    pub(crate) fn begin(&mut self, tag: &str, classes: &str, id: &str) -> usize {
        self.flush();
        let element = self.index.elements.len();
        let parent = self.stack.last_mut().map(|frame| {
            frame.skip_lf = false;
            frame.children += 1;
            frame.element
        });
        let block_root = self.block.is_none() && tag != "section";
        if block_root {
            let ordinal = if self.scope == Scope::Body {
                self.body_blocks
            } else {
                0
            };
            self.block = Some(self.index.blocks.len());
            self.index.blocks.push(SourceBlock {
                scope: self.scope,
                ordinal,
                element,
                segments: self.index.segments.len()..self.index.segments.len(),
                text: self.index.text.len()..self.index.text.len(),
                atomized: OnceLock::new(),
            });
        }
        let start = self.position();
        self.index.elements.push(Element {
            tag: tag.to_owned(),
            classes: classes.to_owned(),
            parent,
            span: Span { start, end: start },
        });
        if !id.is_empty() {
            self.index.ids.entry(id.to_owned()).or_insert(element);
        }
        let inline = matches!(
            tag,
            "em" | "strong" | "u" | "s" | "sub" | "sup" | "code" | "span" | "a"
        ) && !classes.split_ascii_whitespace().any(|c| c == "note-ref");
        let descend = atomizable(tag, classes)
            || inline
            || matches!(
                tag,
                "section" | "thead" | "tbody" | "tfoot" | "tr" | "td" | "th"
            );
        let atomic = self.opaque.is_none() && self.block.is_some() && !descend;
        if atomic {
            self.opaque = Some(self.stack.len());
        }
        self.stack.push(Frame {
            element,
            children: 0,
            block_root,
            atomic,
            skip_lf: tag == "pre",
            text_start: self.index.text.len(),
            segment_start: self.index.segments.len(),
        });
        if tag == "tr" && self.opaque.is_none() {
            self.object(AtomKind::Row);
        }
        element
    }

    pub(crate) fn link(&mut self, href: &str, kind: LinkKind) {
        self.index.links.push(Link {
            element: self.stack.last().expect("Link element is open").element,
            href: href.to_owned(),
            kind,
        });
    }

    pub(crate) fn image(&mut self, href: &str) {
        if let (Some(frame), Some(block)) = (self.stack.last(), self.block) {
            self.index.images.push(super::index::ImageOccurrence {
                element: frame.element,
                block,
                href: href.to_owned(),
            });
        }
    }

    pub(crate) fn text(&mut self, text: &str) {
        let clean = if text.contains('\0') {
            Cow::Owned(text.replace('\0', ""))
        } else {
            Cow::Borrowed(text)
        };
        if clean.is_empty() {
            return;
        }
        // HTML ignores NUL and one initial LF directly inside pre.
        let frame = self.stack.last_mut().expect("Text has a semantic parent");
        let text = if std::mem::take(&mut frame.skip_lf) {
            clean.strip_prefix('\n').unwrap_or(&clean)
        } else {
            &clean
        };
        if text.is_empty() {
            return;
        }
        if let Some(run) = self.pending {
            self.index.text.push_str(text);
            self.index.runs[run].text.end = self.index.text.len();
            return;
        }
        let start = self.position();
        let frame = self.stack.last_mut().expect("Text has a semantic parent");
        let child = frame.children;
        frame.children += 1;
        self.pending = Some(self.index.runs.len());
        self.index.runs.push(TextRun {
            parent: frame.element,
            child,
            text: self.index.text.len()..self.index.text.len() + text.len(),
            span: Span { start, end: start },
        });
        self.index.text.push_str(text);
    }

    fn flush(&mut self) {
        let Some(run) = self.pending.take() else {
            return;
        };
        if self.opaque.is_none() {
            self.index.segments.push(Segment {
                kind: None,
                text: self.index.runs[run].text.clone(),
            });
        }
        self.index.runs[run].span.end = self.position();
    }

    fn object(&mut self, kind: AtomKind) {
        self.index.segments.push(Segment {
            kind: Some(kind),
            text: self.index.text.len()..self.index.text.len(),
        });
    }

    pub(crate) fn end(&mut self) {
        self.flush();
        let frame = self.stack.last().expect("Semantic element is open");
        let node = &self.index.elements[frame.element];
        if frame.atomic {
            let kind = match node.tag.as_str() {
                "br" => AtomKind::Break,
                "img" => AtomKind::Image,
                "a" if node
                    .classes
                    .split_ascii_whitespace()
                    .any(|c| c == "note-ref") =>
                {
                    AtomKind::NoteMarker
                }
                _ => AtomKind::Terminal,
            };
            self.index.segments.push(Segment {
                kind: Some(kind),
                text: frame.text_start..self.index.text.len(),
            });
            self.opaque = None;
        } else if self.opaque.is_none()
            && self.block.is_some()
            && self.index.segments.len() == frame.segment_start
            && frame.children == 0
            && !(frame.block_root && atomizable(&node.tag, &node.classes) && node.tag != "table")
        {
            self.object(AtomKind::Terminal);
        }
        let end = self.position();
        let frame = self.stack.pop().expect("Semantic element is open");
        self.index.elements[frame.element].span.end = end;
        if frame.block_root {
            let block = &mut self.index.blocks[self.block.take().expect("Block root is active")];
            block.segments.end = self.index.segments.len();
            block.text.end = self.index.text.len();
            if self.scope == Scope::Body {
                self.body_blocks += 1;
            }
        }
    }

    pub(crate) fn finish(mut self) -> SourceIndex {
        self.flush();
        self.index.body_blocks = self.body_blocks as usize;
        #[cfg(all(debug_assertions, feature = "trace_logs"))]
        tracing::debug!(
            blocks = self.index.blocks.len(),
            segments = self.index.segments.len(),
            atomized_blocks = self.index.atomized_blocks(),
            elements = self.index.elements.len(),
            text_runs = self.index.runs.len(),
            text_bytes = self.index.text.len(),
            ids = self.index.ids.len(),
            links = self.index.links.len(),
            unresolved = self
                .index
                .links
                .iter()
                .filter(|link| link
                    .href
                    .strip_prefix('#')
                    .is_some_and(|id| !self.index.ids.contains_key(id)))
                .count(),
            "Source indexed"
        );
        self.index
    }
}
