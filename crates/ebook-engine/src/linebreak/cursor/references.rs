//! Footnote and browser-resource dependencies of the current semantic block.

use crate::dom::{Block, Inline, LinkKind};

pub(super) fn inlines<'a>(items: &'a [Inline], out: &mut Vec<&'a str>) -> bool {
    let mut resources = false;
    for item in items {
        match item {
            Inline::Link {
                href,
                kind: LinkKind::Note,
                content,
            } => {
                out.push(href.trim_start_matches('#'));
                resources |= inlines(content, &mut Vec::new());
            }
            Inline::Emphasis(children)
            | Inline::Strong(children)
            | Inline::Strikethrough(children)
            | Inline::Underline(children)
            | Inline::Subscript(children)
            | Inline::Superscript(children)
            | Inline::Code(children)
            | Inline::Styled {
                content: children, ..
            }
            | Inline::Link {
                content: children, ..
            } => resources |= inlines(children, out),
            Inline::Image { .. } => resources = true,
            Inline::Text(_) | Inline::LineBreak => {}
        }
    }
    resources
}

pub(super) fn block<'a>(block: &'a Block, out: &mut Vec<&'a str>) -> bool {
    let mut resources = false;
    match block {
        Block::Paragraph(items) | Block::Subtitle(items) => resources = inlines(items, out),
        Block::Section(section) => {
            for line in &section.title {
                resources |= inlines(line, out);
            }
            for child in section.epigraphs.iter().chain(&section.children) {
                resources |= self::block(child, out);
            }
        }
        Block::Cite(children) | Block::Epigraph(children) => {
            for child in children {
                resources |= self::block(child, out);
            }
        }
        Block::Poem(poem) => {
            for line in poem.title.iter().chain(&poem.text_authors) {
                resources |= inlines(line, out);
            }
            for child in &poem.epigraphs {
                resources |= self::block(child, out);
            }
            for stanza in &poem.stanzas {
                for line in stanza.title.iter().chain(&stanza.verses) {
                    resources |= inlines(line, out);
                }
            }
        }
        Block::Table(table) => {
            resources = true;
            for row in &table.rows {
                for cell in &row.cells {
                    inlines(&cell.content, out);
                }
            }
        }
        Block::Styled { inner, .. } => resources = self::block(inner, out),
        Block::Image { .. } | Block::Cover { .. } => resources = true,
        Block::EmptyLine => {}
    }
    resources
}
