//! FB2 inline parsing for paragraph-like nodes.
//!
//! This module keeps inline-only FB2 tags separate from block normalization in
//! `fb2.rs`. It preserves source text as-is, including non-breaking spaces,
//! maps `<br/>` to [`Inline::LineBreak`], and keeps inline images inside the
//! surrounding paragraph flow.

use roxmltree::Node;

use crate::dom::{Inline, LinkKind};

use super::{attr, href, tag, ParseStats};

pub(super) fn parse_inlines(node: Node<'_, '_>, stats: &mut ParseStats) -> Vec<Inline> {
    let mut out = Vec::new();
    for child in node.children() {
        append_inline_node(&mut out, child, stats);
    }
    out
}

pub(super) fn append_inline_node(
    out: &mut Vec<Inline>,
    node: Node<'_, '_>,
    stats: &mut ParseStats,
) {
    if node.is_text() {
        if let Some(text) = node.text() {
            out.push(Inline::Text(text.to_string()));
        }
    } else if node.is_element() {
        match tag(node) {
            "emphasis" => out.push(Inline::Emphasis(parse_inlines(node, stats))),
            "strong" => out.push(Inline::Strong(parse_inlines(node, stats))),
            "strikethrough" => out.push(Inline::Strikethrough(parse_inlines(node, stats))),
            "underline" => out.push(Inline::Underline(parse_inlines(node, stats))),
            "sub" => out.push(Inline::Subscript(parse_inlines(node, stats))),
            "sup" => out.push(Inline::Superscript(parse_inlines(node, stats))),
            "code" => out.push(Inline::Code(parse_inlines(node, stats))),
            "style" => out.push(Inline::Styled {
                name: attr(node, "name").unwrap_or_default().to_string(),
                content: parse_inlines(node, stats),
            }),
            "a" => out.push(parse_link(node, stats)),
            "image" => {
                if let Some(href) = href(node) {
                    out.push(Inline::Image { href });
                }
            }
            "br" => {
                #[cfg(all(debug_assertions, feature = "trace_logs"))]
                stats.record_line_break();
                out.push(Inline::LineBreak);
            }
            // Unknown inline tag: keep its textual/inline content.
            _ => out.extend(parse_inlines(node, stats)),
        }
    }
}

pub(super) fn has_meaningful_inlines(items: &[Inline]) -> bool {
    items.iter().any(inline_has_meaningful_content)
}

fn inline_has_meaningful_content(item: &Inline) -> bool {
    match item {
        Inline::Text(text) => !text
            .bytes()
            .all(|b| matches!(b, b' ' | b'\t' | b'\n' | b'\r')),
        Inline::Emphasis(content)
        | Inline::Strong(content)
        | Inline::Strikethrough(content)
        | Inline::Underline(content)
        | Inline::Subscript(content)
        | Inline::Superscript(content)
        | Inline::Code(content)
        | Inline::Styled { content, .. }
        | Inline::Link { content, .. } => has_meaningful_inlines(content),
        Inline::Image { .. } | Inline::LineBreak => true,
    }
}

fn parse_link(node: Node<'_, '_>, stats: &mut ParseStats) -> Inline {
    let href = href(node).unwrap_or_default();
    let kind = match attr(node, "type") {
        Some("note") => LinkKind::Note,
        _ if href.starts_with('#') => LinkKind::Internal,
        _ => LinkKind::External,
    };
    Inline::Link {
        href,
        kind,
        content: parse_inlines(node, stats),
    }
}
