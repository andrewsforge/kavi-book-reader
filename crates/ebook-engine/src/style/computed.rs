//! Effective text and box geometry shared by native layout and presentation.

mod lengths;
mod presentation;

use simplecss::Declaration;

use crate::style::TextAlign;
use lengths::{border, box_length, length, shorthand, LengthContext};

/// CSS relative weight shared by the cascade and semantic strong markup.
pub(crate) const fn bolder_weight(weight: u16) -> u16 {
    if weight < 350 {
        400
    } else if weight < 550 {
        700
    } else {
        900
    }
}

/// Vertical alignment retained for inline measurement and presentation.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum VerticalAlign {
    /// Align with the parent's baseline.
    #[default]
    Baseline,
    /// Use the browser's subscript baseline.
    Sub,
    /// Use the browser's superscript baseline.
    Super,
    /// Align the box midpoint with the parent's x-height midpoint.
    Middle,
    /// Explicit baseline shift in CSS pixels.
    Offset(f32),
}

/// Admitted border decoration, retained alongside its geometric width.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BorderStyle {
    #[default]
    None,
    Hidden,
    Solid,
    Dotted,
    Dashed,
    Double,
    Groove,
    Ridge,
    Inset,
    Outset,
}

impl BorderStyle {
    /// CSS keyword for the original border decoration.
    #[must_use]
    pub const fn css(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Hidden => "hidden",
            Self::Solid => "solid",
            Self::Dotted => "dotted",
            Self::Dashed => "dashed",
            Self::Double => "double",
            Self::Groove => "groove",
            Self::Ridge => "ridge",
            Self::Inset => "inset",
            Self::Outset => "outset",
        }
    }
}

/// Resolved CSS geometry; family strings are owned by [`StyleDiag::families`].
#[allow(clippy::struct_excessive_bools, reason = "Independent CSS properties")]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ComputedStyle {
    /// Font size in CSS pixels.
    pub font_size: f32,
    /// Computed line height in CSS pixels, without integer rounding.
    pub line_height: f32,
    /// Inherited unitless multiplier; absolute line heights retain `None`.
    pub line_height_factor: Option<f32>,
    /// Actual CSS font weight, rather than a bold/regular approximation.
    pub weight: u16,
    /// Italic or oblique face selection.
    pub italic: bool,
    /// Family index; zero denotes the reader's body stack.
    pub font_family: u16,
    /// Actual document-root size used by rem lengths.
    pub root_font_size: f32,
    /// Margins in CSS pixels.
    pub margin_top: f32,
    pub margin_bottom: f32,
    pub margin_left: f32,
    pub margin_right: f32,
    /// Automatic margins in top/right/bottom/left order; their fixed cost is zero.
    pub margin_auto: [bool; 4],
    /// Padding in CSS pixels.
    pub padding_top: f32,
    pub padding_bottom: f32,
    pub padding_left: f32,
    pub padding_right: f32,
    /// Visible border widths in CSS pixels, in top/right/bottom/left order.
    pub borders: [f32; 4],
    pub(crate) border_widths: [f32; 4],
    /// Border decoration in top/right/bottom/left order.
    pub border_styles: [BorderStyle; 4],
    /// First-line indentation in CSS pixels.
    pub text_indent: f32,
    /// Horizontal text alignment, preserving start versus justification.
    pub align: TextAlign,
    /// Inline baseline alignment.
    pub vertical_align: VerticalAlign,
    /// Exclude this element from layout.
    pub display_none: bool,
    /// Forced breaks around the element.
    pub break_before: bool,
    pub break_after: bool,
    /// Keep the element together when it fits a page.
    pub break_inside_avoid: bool,
    /// Admitted fixed height of a non-text element.
    pub height: Option<f32>,
    /// Relative maximum width used by the reader's epigraph role.
    pub max_width_fraction: Option<f32>,
}

/// Unsupported geometry diagnostics and an encounter-ordered family interner.
#[derive(Debug)]
pub struct StyleDiag {
    /// Values that the existing native style layer cannot resolve.
    pub red: Vec<String>,
    /// Family strings; zero is the body stack.
    pub families: Vec<String>,
}

impl Default for StyleDiag {
    fn default() -> Self {
        Self::new()
    }
}

impl StyleDiag {
    /// Start a layout-local interner without scanning source content.
    #[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument)]
    #[must_use]
    pub fn new() -> Self {
        Self {
            red: Vec::new(),
            families: vec![String::new()],
        }
    }

    pub(crate) fn intern_family(&mut self, family: &str) -> u16 {
        let family = family.trim();
        if let Some(index) = self.families.iter().position(|value| value == family) {
            return u16::try_from(index).unwrap_or(0);
        }
        let Ok(index) = u16::try_from(self.families.len()) else {
            self.red.push("Too many font families".into());
            return 0;
        };
        self.families.push(family.to_owned());
        index
    }
}

impl ComputedStyle {
    /// Compatibility root with the reader's default 16px document-root size.
    #[must_use]
    pub const fn root(font_size: f32, line_height: f32) -> Self {
        Self {
            font_size,
            line_height,
            line_height_factor: Some(line_height / font_size),
            weight: 400,
            italic: false,
            font_family: 0,
            root_font_size: super::reader::DEFAULT_ROOT_SIZE,
            margin_top: 0.0,
            margin_bottom: 0.0,
            margin_left: 0.0,
            margin_right: 0.0,
            margin_auto: [false; 4],
            padding_top: 0.0,
            padding_bottom: 0.0,
            padding_left: 0.0,
            padding_right: 0.0,
            borders: [0.0; 4],
            border_widths: [3.0; 4],
            border_styles: [BorderStyle::None; 4],
            text_indent: 0.0,
            align: TextAlign::Justify,
            vertical_align: VerticalAlign::Baseline,
            display_none: false,
            break_before: false,
            break_after: false,
            break_inside_avoid: false,
            height: None,
            max_width_fraction: None,
        }
    }

    const fn inherit_from(parent: &Self) -> Self {
        Self {
            line_height_factor: parent.line_height_factor,
            weight: parent.weight,
            italic: parent.italic,
            font_family: parent.font_family,
            root_font_size: parent.root_font_size,
            text_indent: parent.text_indent,
            align: parent.align,
            ..Self::root(parent.font_size, parent.line_height)
        }
    }

    /// Horizontal space unavailable to text inside this box.
    #[must_use]
    pub const fn horizontal_inset(&self) -> f32 {
        self.margin_left
            + self.margin_right
            + self.padding_left
            + self.padding_right
            + self.borders[1]
            + self.borders[3]
    }

    /// Vertical contribution preceding this box's content.
    #[must_use]
    pub const fn before(&self) -> f32 {
        self.margin_top + self.padding_top + self.borders[0]
    }

    /// Vertical contribution following this box's content.
    #[must_use]
    pub const fn after(&self) -> f32 {
        self.margin_bottom + self.padding_bottom + self.borders[2]
    }
}

/// Resolve declarations in cascade order against the actual parent and column.
/// Font size is resolved first, so em lengths do not depend on declaration order.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
#[must_use]
pub fn compute(
    decls: &[&Declaration<'_>],
    parent: &ComputedStyle,
    container_width: f32,
    textual: bool,
    diag: &mut StyleDiag,
) -> ComputedStyle {
    let mut style = ComputedStyle::inherit_from(parent);
    for decl in decls
        .iter()
        .filter(|decl| decl.name.eq_ignore_ascii_case("font-size"))
    {
        let value = decl.value.trim();
        if value.eq_ignore_ascii_case("inherit") {
            style.font_size = parent.font_size;
        } else if let Some(px) = length(value, LengthContext::Font, &style, parent, container_width)
            .filter(|px| *px > 0.0)
        {
            style.font_size = px;
        } else {
            diag.red.push(format!("font-size: {value}"));
        }
    }
    if let Some(factor) = style.line_height_factor {
        style.line_height = style.font_size * factor;
    }
    for decl in decls
        .iter()
        .filter(|decl| decl.name.eq_ignore_ascii_case("line-height"))
        .chain(
            decls
                .iter()
                .filter(|decl| !decl.name.eq_ignore_ascii_case("line-height")),
        )
    {
        apply(
            &mut style,
            decl.name,
            decl.value.trim(),
            parent,
            container_width,
            textual,
            diag,
        );
    }
    style
}

#[allow(
    clippy::too_many_arguments,
    reason = "CSS property resolution contexts"
)]
fn apply(
    style: &mut ComputedStyle,
    name: &str,
    value: &str,
    parent: &ComputedStyle,
    width: f32,
    textual: bool,
    diag: &mut StyleDiag,
) {
    let name = name.to_ascii_lowercase();
    let flag = |diag: &mut StyleDiag| diag.red.push(format!("{name}: {value}"));
    match name.as_str() {
        "font-size" => {}
        "font-family" => {
            style.font_family = if value.eq_ignore_ascii_case("inherit") {
                parent.font_family
            } else {
                diag.intern_family(value)
            };
        }
        "font-weight" | "font-style" | "line-height" => {
            apply_font(style, &name, value, parent, width, diag);
        }
        "text-align" => match value.to_ascii_lowercase().as_str() {
            "justify" => style.align = TextAlign::Justify,
            "left" => style.align = TextAlign::Left,
            "start" => style.align = TextAlign::Start,
            "center" => style.align = TextAlign::Center,
            "right" => style.align = TextAlign::Right,
            "end" => style.align = TextAlign::End,
            "inherit" => style.align = parent.align,
            _ => flag(diag),
        },
        "vertical-align" => {
            let alignment = match value.to_ascii_lowercase().as_str() {
                "baseline" => Some(VerticalAlign::Baseline),
                "sub" => Some(VerticalAlign::Sub),
                "super" => Some(VerticalAlign::Super),
                "middle" => Some(VerticalAlign::Middle),
                _ => length(value, LengthContext::Vertical, style, parent, width)
                    .map(VerticalAlign::Offset),
            };
            if let Some(alignment) = alignment {
                style.vertical_align = alignment;
            } else {
                flag(diag);
            }
        }
        "text-indent" => {
            if let Some(px) = length(value, LengthContext::Box, style, parent, width) {
                style.text_indent = px;
            } else {
                flag(diag);
            }
        }
        "margin" | "padding" => shorthand(value, style, parent, width, diag, &name),
        "margin-top" | "margin-bottom" | "margin-left" | "margin-right" | "padding-top"
        | "padding-bottom" | "padding-left" | "padding-right" => {
            box_length(value, style, parent, width, diag, &name);
        }
        "display" => match value.to_ascii_lowercase().as_str() {
            "none" => style.display_none = true,
            "block" => style.display_none = false,
            _ => flag(diag),
        },
        "page-break-before" | "break-before" | "page-break-after" | "break-after" => {
            let forced = match value.to_ascii_lowercase().as_str() {
                "always" | "page" | "left" | "right" => Some(true),
                "auto" | "avoid" => Some(false),
                _ => None,
            };
            if let Some(forced) = forced {
                if name.ends_with("before") {
                    style.break_before = forced;
                } else {
                    style.break_after = forced;
                }
            } else {
                flag(diag);
            }
        }
        "page-break-inside" | "break-inside" => match value.to_ascii_lowercase().as_str() {
            "avoid" | "avoid-page" => style.break_inside_avoid = true,
            "auto" => style.break_inside_avoid = false,
            _ => flag(diag),
        },
        "height" => {
            if textual {
                flag(diag);
            } else if let Some(px) =
                length(value, LengthContext::Box, style, parent, width).filter(|n| *n >= 0.0)
            {
                style.height = Some(px);
            } else {
                flag(diag);
            }
        }
        "max-width" => {
            style.max_width_fraction = value
                .strip_suffix('%')
                .and_then(|n| n.parse::<f32>().ok())
                .filter(|n| n.is_finite() && *n >= 0.0)
                .map(|n| n / 100.0);
        }
        property if property.starts_with("border") => border(value, style, parent, width, property),
        _ => {}
    }
}

fn apply_font(
    style: &mut ComputedStyle,
    name: &str,
    value: &str,
    parent: &ComputedStyle,
    width: f32,
    diag: &mut StyleDiag,
) {
    let flag = |diag: &mut StyleDiag| diag.red.push(format!("{name}: {value}"));
    match name {
        "font-weight" => {
            let weight = match value.to_ascii_lowercase().as_str() {
                "normal" => Some(400),
                "bold" => Some(700),
                "inherit" => Some(parent.weight),
                "bolder" => Some(bolder_weight(parent.weight)),
                "lighter" => Some(if parent.weight < 550 {
                    100
                } else if parent.weight < 750 {
                    400
                } else {
                    700
                }),
                number => number
                    .parse::<u16>()
                    .ok()
                    .filter(|n| (1..=1000).contains(n)),
            };
            if let Some(weight) = weight {
                style.weight = weight;
            } else {
                flag(diag);
            }
        }
        "font-style" => match value.to_ascii_lowercase().as_str() {
            "italic" | "oblique" => style.italic = true,
            "normal" => style.italic = false,
            "inherit" => style.italic = parent.italic,
            _ => flag(diag),
        },
        "line-height" => {
            if value.eq_ignore_ascii_case("inherit") {
                style.line_height_factor = parent.line_height_factor;
                style.line_height = parent
                    .line_height_factor
                    .map_or(parent.line_height, |n| n * style.font_size);
            } else if let Some(px) =
                length(value, LengthContext::Line, style, parent, width).filter(|n| *n >= 0.0)
            {
                style.line_height = px;
                style.line_height_factor = value.parse::<f32>().ok();
            } else {
                flag(diag);
            }
        }
        _ => {}
    }
}
