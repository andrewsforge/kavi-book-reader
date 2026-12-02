//! HTML-equivalent quotation traversal inside container blocks.

use crate::dom::Block;

/// A container's HTML child after expanding quotations (mirroring `html.rs`):
/// `Cite` is rendered flat — gap, paragraphs with in-cite margins, gap.
pub(super) enum ChildView<'a> {
    /// `<div class="cite-gap">` (16px).
    Gap,
    /// A block node; `in_cite` means a paragraph inside an expanded quotation (margins −48px).
    Node(&'a Block, bool),
}

/// Expanded iteration over a container's children — 1 callback call = 1 HTML node.
pub(super) fn flat_children<'a>(children: &'a [Block], f: &mut impl FnMut(ChildView<'a>)) {
    for b in children {
        if let Block::Cite(inner) = b {
            f(ChildView::Gap);
            flat_cite(inner, f);
            f(ChildView::Gap);
        } else {
            f(ChildView::Node(b, false));
        }
    }
}

fn flat_cite<'a>(children: &'a [Block], f: &mut impl FnMut(ChildView<'a>)) {
    for b in children {
        match b {
            Block::Paragraph(_) | Block::Subtitle(_) => f(ChildView::Node(b, true)),
            Block::Cite(inner) => flat_cite(inner, f),
            other => f(ChildView::Node(other, false)),
        }
    }
}
