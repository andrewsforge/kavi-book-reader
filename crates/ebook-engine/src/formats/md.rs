//! Markdown → [`Document`] (via `pulldown-cmark`).
//!
//! Event-based parsing: block tags (paragraph, heading, list item, code block)
//! go into `body`, while inline ones (em/strong/strike/link) are assembled via
//! a stack. List and blockquote wrappers are simplified for now (TODO).

use pulldown_cmark::{Event, Parser, Tag};

use crate::dom::{Block, Document, Inline, LinkKind};

enum Wrap {
    Para,
    Heading,
    Item,
    Code,
    Emphasis,
    Strong,
    Strike,
    Link(String),
    Image(String),
}

#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
#[must_use]
pub fn parse(md: &str) -> Document {
    let mut doc = Document::default();
    let mut stack: Vec<(Wrap, Vec<Inline>)> = Vec::new();

    for ev in Parser::new(md) {
        match ev {
            Event::Start(tag) => {
                if let Some(w) = start_wrap(tag) {
                    stack.push((w, Vec::new()));
                }
            }
            Event::End(_) => close(&mut stack, &mut doc),
            Event::Text(t) => push_inline(&mut stack, Inline::Text(t.to_string())),
            Event::Code(t) => {
                push_inline(&mut stack, Inline::Code(vec![Inline::Text(t.to_string())]));
            }
            Event::SoftBreak => push_inline(&mut stack, Inline::Text(" ".to_string())),
            Event::HardBreak => push_inline(&mut stack, Inline::LineBreak),
            _ => {}
        }
    }
    doc
}

fn start_wrap(tag: Tag) -> Option<Wrap> {
    Some(match tag {
        Tag::Paragraph => Wrap::Para,
        Tag::Heading { .. } => Wrap::Heading,
        Tag::Item => Wrap::Item,
        Tag::CodeBlock(_) => Wrap::Code,
        Tag::Emphasis => Wrap::Emphasis,
        Tag::Strong => Wrap::Strong,
        Tag::Strikethrough => Wrap::Strike,
        Tag::Link { dest_url, .. } => Wrap::Link(dest_url.to_string()),
        Tag::Image { dest_url, .. } => Wrap::Image(dest_url.to_string()),
        // List / BlockQuote / Table … — skip the wrapper, the content remains.
        _ => return None,
    })
}

fn push_inline(stack: &mut [(Wrap, Vec<Inline>)], inl: Inline) {
    if let Some(top) = stack.last_mut() {
        top.1.push(inl);
    }
}

fn close(stack: &mut Vec<(Wrap, Vec<Inline>)>, doc: &mut Document) {
    let Some((wrap, inlines)) = stack.pop() else {
        return;
    };
    match wrap {
        Wrap::Para | Wrap::Item => doc.body.push(Block::Paragraph(inlines)),
        Wrap::Heading => doc.body.push(Block::Subtitle(inlines)),
        Wrap::Code => doc.body.push(Block::Paragraph(vec![Inline::Code(inlines)])),
        Wrap::Emphasis => push_inline(stack, Inline::Emphasis(inlines)),
        Wrap::Strong => push_inline(stack, Inline::Strong(inlines)),
        Wrap::Strike => push_inline(stack, Inline::Strikethrough(inlines)),
        Wrap::Link(url) => {
            let kind = if url.starts_with('#') {
                LinkKind::Internal
            } else {
                LinkKind::External
            };
            push_inline(
                stack,
                Inline::Link {
                    href: url,
                    kind,
                    content: inlines,
                },
            );
        }
        Wrap::Image(url) => push_inline(stack, Inline::Image { href: url }),
    }
}
