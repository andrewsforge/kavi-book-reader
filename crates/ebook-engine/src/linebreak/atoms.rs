//! Paragraph atomization: words, whitespace kinds, glyph-advance widths and hyphen segments.
//!
//! Mirrors descendant `atoms()` in the paginator: formatting wrappers are transparent,
//! text runs and hyphen segments have distinct addresses, and note markers stay atomic.

use super::Ctx;
use crate::dom::{Inline, LinkKind};
use crate::source::text::{hyphen_split, split_keep_spaces};
pub(super) use crate::source::text::{space_kind, SP_BREAK, SP_NONE, SP_STICKY};

/// An empty wrapper keeps an address without interrupting whitespace collapsing.
pub(super) const EMPTY_INLINE: u8 = 4;
/// Geometry comes from the containing body/note descendant address.
pub(super) const INLINE_IMAGE: u8 = 5;

pub(super) use crate::style::computed::bolder_weight as strong_weight;

/// Emit addressed widths and note markers; return false when image geometry is missing.
#[allow(
    clippy::too_many_arguments,
    reason = "inline face and descendant start address"
)]
#[must_use]
pub(super) fn each_atom_full(
    inlines: &[Inline],
    weight: u16,
    italic: bool,
    size: f32,
    family: u16,
    cx: &Ctx<'_>,
    first_atom: u32,
    f: &mut impl FnMut(f32, u8, bool, Option<u32>),
) -> bool {
    let mut atom = first_atom;
    let mut complete = true;
    each_atom_dyn(
        inlines,
        weight,
        italic,
        size,
        family,
        cx,
        &mut |mut width, kind, br, note| {
            if kind == INLINE_IMAGE {
                if let Some(image) = cx
                    .images
                    .get(&(cx.note_scope, cx.block, atom))
                    .filter(|image| image.kind == super::ImageKind::Inline)
                {
                    width = image.width;
                    #[cfg(all(debug_assertions, feature = "trace_logs"))]
                    tracing::trace!(note = ?cx.note_scope, block = cx.block, atom, width = image.width, above = image.above, below = image.below, "inline image line geometry");
                } else {
                    complete = false;
                    #[cfg(all(debug_assertions, feature = "trace_logs"))]
                    tracing::trace!(note = ?cx.note_scope, block = cx.block, atom, "Missing inline image geometry");
                }
            }
            f(width, kind, br, note);
            atom += 1;
        },
    );
    complete
}

/// Internal dyn recursion (generic recursion blows up monomorphization).
#[allow(clippy::too_many_arguments, reason = "layout context")]
fn each_atom_dyn(
    inlines: &[Inline],
    weight: u16,
    italic: bool,
    size: f32,
    family: u16,
    cx: &Ctx<'_>,
    f: &mut dyn FnMut(f32, u8, bool, Option<u32>),
) {
    let m = cx.m;
    let span_words = |c: &[Inline],
                      b: u16,
                      i: bool,
                      px: f32,
                      fam: u16,
                      f: &mut dyn FnMut(f32, u8, bool, Option<u32>)| {
        let mut empty = true;
        each_atom_dyn(c, b, i, px, fam, cx, &mut |w, k, br, n| {
            f(w, k, br, n);
            empty = false;
        });
        if empty {
            f(0.0, EMPTY_INLINE, false, None);
        }
    };
    let mut items = inlines.iter().peekable();
    while let Some(inl) = items.next() {
        match inl {
            Inline::Text(t) => {
                let mut text = std::borrow::Cow::Borrowed(t.as_str());
                while let Some(Inline::Text(next)) = items.peek() {
                    text.to_mut().push_str(next);
                    items.next();
                }
                // The combination's exact table if it was measured (T-005); otherwise
                // the closest/base one with advance scale ∝ size.
                let (face, fscale, fspace) = m.face_for(family, size, weight, italic);
                for piece in split_keep_spaces(&text) {
                    let kind = space_kind(piece);
                    if kind == SP_NONE {
                        for seg in hyphen_split(piece) {
                            f(face.text_width(seg) * fscale, SP_NONE, false, None);
                        }
                    } else {
                        #[allow(
                            clippy::cast_precision_loss,
                            reason = "whitespace piece length is small"
                        )]
                        let n = if kind == SP_BREAK {
                            1.0
                        } else {
                            piece.chars().count() as f32
                        };
                        f(fspace * fscale * n, kind, false, None);
                    }
                }
            }
            Inline::LineBreak => f(0.0, SP_NONE, true, None),
            Inline::Link {
                href,
                kind,
                content,
            } => {
                if *kind != LinkKind::Note {
                    span_words(content, weight, italic, size, family, f);
                    continue;
                }
                let note = cx.note_index.get(href.trim_start_matches('#')).copied();
                if contains_image(content) {
                    f(0.0, INLINE_IMAGE, false, note);
                    continue;
                }
                let mut width = 0.0;
                each_atom_dyn(
                    content,
                    weight,
                    italic,
                    size * cx.styles.sup_scale,
                    family,
                    cx,
                    &mut |advance, _, _, _| width += advance,
                );
                f(width, SP_NONE, false, note);
            }
            Inline::Emphasis(c) => span_words(c, weight, true, size, family, f),
            Inline::Strong(c) => span_words(c, strong_weight(weight), italic, size, family, f),
            Inline::Code(c) => span_words(
                c,
                weight,
                italic,
                size * cx.styles.code_scale,
                super::roles::MONOSPACE_FAMILY,
                f,
            ),
            Inline::Subscript(c) | Inline::Superscript(c) => {
                span_words(c, weight, italic, size * cx.styles.sup_scale, family, f);
            }
            Inline::Underline(c) | Inline::Strikethrough(c) => {
                span_words(c, weight, italic, size, family, f);
            }
            Inline::Styled { content, .. } => {
                span_words(content, weight, italic, size, family, f);
            }
            Inline::Image { .. } => f(0.0, INLINE_IMAGE, false, None),
        }
    }
}

fn contains_image(content: &[Inline]) -> bool {
    content.iter().any(|inline| match inline {
        Inline::Image { .. } => true,
        Inline::Emphasis(children)
        | Inline::Strong(children)
        | Inline::Code(children)
        | Inline::Underline(children)
        | Inline::Strikethrough(children)
        | Inline::Subscript(children)
        | Inline::Superscript(children)
        | Inline::Link {
            content: children, ..
        }
        | Inline::Styled {
            content: children, ..
        } => contains_image(children),
        Inline::Text(_) | Inline::LineBreak => false,
    })
}
