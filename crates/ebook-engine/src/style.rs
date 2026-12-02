//! Mapping document elements to their visual style
//! (metrics, font face, indents, alignment).
//!
//! No font engines here: actual glyph widths come from the webview
//! (see `metrics`); this module holds only the domain styling rules for FB2.
//! For EPUB, CSS parsing (`simplecss`) is layered on top of the same model.

pub mod cascade;
pub mod computed;
pub mod reader;

use crate::dom::Inline;

/// Base layout theme (set by the application).
#[derive(Clone, Copy, Debug)]
pub struct Theme {
    /// Base font size, px.
    pub font_size: f32,
    /// Line-height multiplier.
    pub line_height: f32,
}

impl Default for Theme {
    fn default() -> Self {
        Self {
            font_size: 18.0,
            line_height: 1.4,
        }
    }
}

/// Inline font face, accumulated while descending the markup.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TextStyle {
    pub bold: bool,
    pub italic: bool,
    pub monospace: bool,
}

/// Paragraph block kind — determines metrics, alignment and indents.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParaKind {
    Title { level: u8 },
    Subtitle,
    Paragraph,
    Verse,
    Epigraph,
    Cite,
}

/// Horizontal paragraph alignment.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TextAlign {
    #[default]
    Justify,
    /// Physical left alignment without justification.
    Left,
    /// Logical start alignment, dependent on text direction.
    Start,
    Center,
    Right,
    /// Logical end alignment, dependent on text direction.
    End,
}

/// Computed paragraph style (our own types, no font engines).
#[derive(Clone, Copy, Debug)]
pub struct ParaStyle {
    /// Paragraph font size, px.
    pub font_size: f32,
    /// Line height, px.
    pub line_height: f32,
    pub base: TextStyle,
    pub align: TextAlign,
    pub space_before: f32,
    pub space_after: f32,
    /// First-line indent (red-line), px. (TODO: applied at render time.)
    pub first_indent: f32,
}

impl ParaKind {
    #[must_use]
    pub fn style(self, theme: Theme) -> ParaStyle {
        let em = theme.font_size;
        let lh = |scale: f32| {
            (
                theme.font_size * scale,
                theme.font_size * scale * theme.line_height,
            )
        };
        match self {
            Self::Title { level } => ParaStyle {
                font_size: lh(0.2_f32.mul_add(-f32::from(level), 1.8).max(1.1)).0,
                line_height: lh(0.2_f32.mul_add(-f32::from(level), 1.8).max(1.1)).1,
                base: TextStyle {
                    bold: true,
                    ..Default::default()
                },
                align: TextAlign::Center,
                space_before: em * 1.2,
                space_after: em * 0.8,
                first_indent: 0.0,
            },
            Self::Subtitle => ParaStyle {
                font_size: lh(1.15).0,
                line_height: lh(1.15).1,
                base: TextStyle {
                    bold: true,
                    ..Default::default()
                },
                align: TextAlign::Center,
                space_before: em * 0.8,
                space_after: em * 0.4,
                first_indent: 0.0,
            },
            Self::Paragraph => ParaStyle {
                font_size: lh(1.0).0,
                line_height: lh(1.0).1,
                base: TextStyle::default(),
                align: TextAlign::Justify,
                space_before: 0.0,
                space_after: 0.0,
                first_indent: em * 1.5,
            },
            Self::Verse => ParaStyle {
                font_size: lh(1.0).0,
                line_height: lh(1.0).1,
                base: TextStyle::default(),
                align: TextAlign::Justify,
                space_before: 0.0,
                space_after: 0.0,
                first_indent: 0.0,
            },
            Self::Epigraph => ParaStyle {
                font_size: lh(0.95).0,
                line_height: lh(0.95).1,
                base: TextStyle {
                    italic: true,
                    ..Default::default()
                },
                align: TextAlign::Right,
                space_before: em * 0.5,
                space_after: em * 0.5,
                first_indent: 0.0,
            },
            Self::Cite => ParaStyle {
                font_size: lh(1.0).0,
                line_height: lh(1.0).1,
                base: TextStyle {
                    italic: true,
                    ..Default::default()
                },
                align: TextAlign::Justify,
                space_before: em * 0.4,
                space_after: em * 0.4,
                first_indent: em * 1.5,
            },
        }
    }
}

/// Flatten inlines into plain "text + font face" spans (input of the line-breaker).
#[must_use]
pub fn flatten(inlines: &[Inline], base: TextStyle) -> Vec<(String, TextStyle)> {
    let mut out = Vec::new();
    push_inlines(inlines, base, &mut out);
    out
}

fn push_inlines(inlines: &[Inline], style: TextStyle, out: &mut Vec<(String, TextStyle)>) {
    for inl in inlines {
        match inl {
            Inline::Text(t) => out.push((t.clone(), style)),
            Inline::Emphasis(c) => push_inlines(
                c,
                TextStyle {
                    italic: true,
                    ..style
                },
                out,
            ),
            Inline::Strong(c) => push_inlines(
                c,
                TextStyle {
                    bold: true,
                    ..style
                },
                out,
            ),
            Inline::Code(c) => push_inlines(
                c,
                TextStyle {
                    monospace: true,
                    ..style
                },
                out,
            ),
            Inline::Styled { content, .. } | Inline::Link { content, .. } => {
                push_inlines(content, style, out);
            }
            // Underline/strikethrough/sub-/superscript — font face left unchanged for now.
            Inline::Underline(c)
            | Inline::Strikethrough(c)
            | Inline::Subscript(c)
            | Inline::Superscript(c) => push_inlines(c, style, out),
            Inline::LineBreak => out.push(("\n".to_string(), style)),
            Inline::Image { .. } => {} // inline images — later
        }
    }
}
