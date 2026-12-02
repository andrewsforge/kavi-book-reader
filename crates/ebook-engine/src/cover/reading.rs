//! Normalize only the opening cover while preserving authored content and fragment indices.

use crate::dom::{Block, Document, Inline, Section};

/// Put the declared embedded cover first, reusing a leading image-only cover when possible.
///
/// Unresolved/empty resources and books without declared cover metadata are unchanged.
/// Library preview fallback images are deliberately not used as reading covers.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn prepare_for_reading(doc: &mut Document) {
    let Some(href) = doc
        .meta
        .cover_href
        .clone()
        .filter(|href| doc.image(href).is_some_and(|image| !image.data.is_empty()))
    else {
        return;
    };
    if promote_leading(&mut doc.body, &href) == Some(true) {
        #[cfg(all(debug_assertions, feature = "trace_logs"))]
        tracing::trace!(%href, "Reused opening cover");
        return;
    }
    if doc
        .stylesheets
        .iter()
        .any(|(fragment, _)| *fragment == u32::MAX)
    {
        #[cfg(all(debug_assertions, feature = "trace_logs"))]
        tracing::trace!("Cover omitted: fragment index range exhausted");
        return;
    }
    #[cfg(all(debug_assertions, feature = "trace_logs"))]
    tracing::trace!(%href, "Prepending declared cover");
    doc.body.insert(0, Block::Cover { href });
    for (fragment, _) in &mut doc.stylesheets {
        *fragment += 1;
    }
}

fn same_image(href: &str, cover: &str) -> bool {
    href.trim_start_matches('#') == cover.trim_start_matches('#')
}

fn image_only(line: &[Inline], cover: &str, count: &mut usize) -> bool {
    line.iter().all(|inline| match inline {
        Inline::Text(text) => text.trim().is_empty(),
        Inline::LineBreak => true,
        Inline::Image { href } if same_image(href, cover) => {
            *count += 1;
            *count == 1
        }
        Inline::Emphasis(content)
        | Inline::Strong(content)
        | Inline::Underline(content)
        | Inline::Strikethrough(content)
        | Inline::Subscript(content)
        | Inline::Superscript(content)
        | Inline::Code(content)
        | Inline::Styled { content, .. } => image_only(content, cover, count),
        // A link is authored navigation, not merely a presentation wrapper.
        _ => false,
    })
}

fn cover_paragraph(block: &Block, cover: &str) -> bool {
    let Block::Paragraph(line) = block else {
        return false;
    };
    let mut count = 0;
    image_only(line, cover, &mut count) && count == 1
}

// None means an empty section produced no visible content; continue to the next sibling.
fn promote_leading(blocks: &mut [Block], cover: &str) -> Option<bool> {
    for block in blocks {
        match block {
            Block::Section(section) if section.title.is_empty() => {
                if let Some(found) = promote_leading(&mut section.epigraphs, cover)
                    .or_else(|| promote_leading(&mut section.children, cover))
                {
                    return Some(found);
                }
            }
            Block::Cover { href } => return Some(same_image(href, cover)),
            Block::Image { href } if same_image(href, cover) => {
                *block = Block::Cover {
                    href: cover.to_owned(),
                };
                return Some(true);
            }
            Block::Styled { key, inner } if cover_paragraph(inner, cover) => {
                let image = Block::Cover {
                    href: cover.to_owned(),
                };
                // Keep the paragraph's navigation target without its text-line box/margins.
                *block = if key.id.is_empty() {
                    image
                } else {
                    Block::Section(Section {
                        id: Some(key.id.clone()),
                        children: vec![image],
                        ..Section::default()
                    })
                };
                return Some(true);
            }
            other if cover_paragraph(other, cover) => {
                *other = Block::Cover {
                    href: cover.to_owned(),
                };
                return Some(true);
            }
            _ => return Some(false),
        }
    }
    None
}
