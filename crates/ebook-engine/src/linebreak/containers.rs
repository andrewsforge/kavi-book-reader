//! Descendant-addressed text flow inside epigraphs, poems and nested sections.

use crate::dom::{Block, Inline};

use super::children::{flat_children, ChildView};
use super::{para_at, Ctx, FlowLine, Kind};

/// Emit one container's descendants without changing its top-level block index.
pub(super) fn emit(
    block: &Block,
    width: f32,
    italic: bool,
    level: u8,
    atom: &mut u32,
    cx: &mut Ctx<'_>,
) {
    let start = cx.flow.lines.len();
    match block {
        Block::Paragraph(line) => text(line, Kind::Body, width, italic, atom, cx),
        Block::Subtitle(line) => text(line, Kind::Subtitle, width, italic, atom, cx),
        Block::Epigraph(items) => {
            let style = cx.styles.epigraph;
            children(
                items,
                width * style.max_width_fraction.unwrap_or(1.0),
                true,
                level,
                atom,
                cx,
            );
            margins(start, style.before(), style.after(), cx);
        }
        Block::Cite(_) => children(std::slice::from_ref(block), width, italic, level, atom, cx),
        Block::Poem(poem) => {
            if !poem.title.is_empty() {
                text(
                    &joined(&poem.title),
                    Kind::Subtitle,
                    width,
                    italic,
                    atom,
                    cx,
                );
            }
            children(&poem.epigraphs, width, italic, level, atom, cx);
            for stanza in &poem.stanzas {
                if !stanza.title.is_empty() {
                    text(
                        &joined(&stanza.title),
                        Kind::Subtitle,
                        width,
                        italic,
                        atom,
                        cx,
                    );
                }
                for line in &stanza.verses {
                    text(line, Kind::Verse, width, italic, atom, cx);
                }
                terminal(cx.styles.gap, atom, cx);
            }
            for author in &poem.text_authors {
                text(author, Kind::Body, width, italic, atom, cx);
            }
            margins(start, cx.styles.poem.before(), cx.styles.poem.after(), cx);
        }
        Block::Section(section) => {
            if let Some(id) = section.id.as_ref().filter(|id| !id.is_empty()) {
                cx.flow.anchors.push((
                    id.clone(),
                    u32::try_from(cx.flow.lines.len()).unwrap_or(u32::MAX),
                ));
            }
            if !section.title.is_empty() {
                text(
                    &joined(&section.title),
                    Kind::Heading(level.clamp(2, 6)),
                    width,
                    italic,
                    atom,
                    cx,
                );
            }
            children(&section.epigraphs, width, italic, level, atom, cx);
            children(
                &section.children,
                width,
                italic,
                level.saturating_add(1),
                atom,
                cx,
            );
        }
        Block::Styled { inner, .. } => emit(inner, width, italic, level, atom, cx),
        Block::EmptyLine => terminal(cx.styles.gap, atom, cx),
        Block::Image { .. } | Block::Cover { .. } => {
            let height = super::images::block_height(cx, *atom);
            terminal(height, atom, cx);
            cx.flow.objects.insert(cx.flow.lines.len() - 1);
        }
        Block::Table(_) => super::tables::emit(cx, atom),
    }
    if cx.flow.lines.len() == start {
        terminal(0.0, atom, cx);
    }
}

fn children(
    items: &[Block],
    width: f32,
    italic: bool,
    level: u8,
    atom: &mut u32,
    cx: &mut Ctx<'_>,
) {
    flat_children(items, &mut |view| match view {
        ChildView::Gap => terminal(cx.styles.gap, atom, cx),
        ChildView::Node(block, in_cite) => emit(
            block,
            if in_cite {
                width - cx.styles.cite.horizontal_inset()
            } else {
                width
            },
            italic || in_cite,
            level,
            atom,
            cx,
        ),
    });
}

fn text(line: &[Inline], kind: Kind, width: f32, italic: bool, atom: &mut u32, cx: &mut Ctx<'_>) {
    let count = para_at(line, kind, width, italic, *atom, cx);
    if count == 0 {
        terminal(0.0, atom, cx);
    } else {
        *atom += count;
    }
}

fn terminal(height: f32, atom: &mut u32, cx: &mut Ctx<'_>) {
    cx.flow.lines.push(FlowLine {
        height,
        block: cx.block,
        atom: *atom,
        flags: 0,
    });
    *atom += 1;
}

fn margins(start: usize, before: f32, after: f32, cx: &mut Ctx<'_>) {
    if let Some(first) = cx.flow.lines.get_mut(start) {
        first.height += before;
        if let Some(last) = cx.flow.lines.last_mut() {
            last.height += after;
        }
    }
}

fn joined(lines: &[Vec<Inline>]) -> Vec<Inline> {
    let mut result = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        if i > 0 {
            result.push(Inline::LineBreak);
        }
        result.extend(line.iter().cloned());
    }
    result
}
