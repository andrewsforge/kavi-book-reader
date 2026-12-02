//! CSS length contexts and admitted box shorthand resolution.

use super::{BorderStyle, ComputedStyle, StyleDiag};

#[derive(Clone, Copy)]
pub(super) enum LengthContext {
    Font,
    Box,
    Line,
    Vertical,
}

pub(super) fn length(
    value: &str,
    context: LengthContext,
    own: &ComputedStyle,
    parent: &ComputedStyle,
    width: f32,
) -> Option<f32> {
    let (em, percent) = match context {
        LengthContext::Font => (parent.font_size, parent.font_size),
        LengthContext::Box => (own.font_size, width),
        LengthContext::Line => (own.font_size, own.font_size),
        LengthContext::Vertical => (own.font_size, own.line_height),
    };
    let value = value.trim().to_ascii_lowercase();
    let number = |text: &str| text.parse::<f32>().ok().filter(|n| n.is_finite());
    let px = if let Some(n) = value.strip_suffix("rem").and_then(number) {
        n * own.root_font_size
    } else if let Some(n) = value.strip_suffix("em").and_then(number) {
        n * em
    } else if let Some(n) = value.strip_suffix("px").and_then(number) {
        n
    } else if let Some(n) = value.strip_suffix("pt").and_then(number) {
        n * 96.0 / 72.0
    } else if let Some(n) = value.strip_suffix('%').and_then(number) {
        n * percent / 100.0
    } else {
        let n = number(&value)?;
        match context {
            LengthContext::Line => n * em,
            LengthContext::Font | LengthContext::Box | LengthContext::Vertical if n == 0.0 => 0.0,
            _ => return None,
        }
    };
    px.is_finite().then_some(px)
}

fn sides(value: &str) -> Option<[&str; 4]> {
    let values: Vec<_> = value.split_whitespace().collect();
    match values.as_slice() {
        [a] => Some([a, a, a, a]),
        [v, h] => Some([v, h, v, h]),
        [t, h, b] => Some([t, h, b, h]),
        [t, r, b, l] => Some([t, r, b, l]),
        _ => None,
    }
}

pub(super) fn shorthand(
    value: &str,
    style: &mut ComputedStyle,
    parent: &ComputedStyle,
    width: f32,
    diag: &mut StyleDiag,
    property: &str,
) {
    let Some(values) = sides(value) else {
        diag.red.push(format!("{property}: {value}"));
        return;
    };
    for (value, side) in values.into_iter().zip(["top", "right", "bottom", "left"]) {
        box_length(
            value,
            style,
            parent,
            width,
            diag,
            &format!("{property}-{side}"),
        );
    }
}

pub(super) fn box_length(
    value: &str,
    style: &mut ComputedStyle,
    parent: &ComputedStyle,
    width: f32,
    diag: &mut StyleDiag,
    property: &str,
) {
    let margin = property.starts_with("margin");
    let px = if margin && value.eq_ignore_ascii_case("auto") {
        Some(0.0)
    } else {
        length(value, LengthContext::Box, style, parent, width)
    };
    let Some(px) = px.filter(|px| margin || *px >= 0.0) else {
        diag.red.push(format!("{property}: {value}"));
        return;
    };
    if margin {
        if let Some(side) = ["top", "right", "bottom", "left"]
            .iter()
            .position(|side| property.ends_with(side))
        {
            style.margin_auto[side] = value.eq_ignore_ascii_case("auto");
        }
    }
    match property {
        "margin-top" => style.margin_top = px,
        "margin-right" => style.margin_right = px,
        "margin-bottom" => style.margin_bottom = px,
        "margin-left" => style.margin_left = px,
        "padding-top" => style.padding_top = px,
        "padding-right" => style.padding_right = px,
        "padding-bottom" => style.padding_bottom = px,
        "padding-left" => style.padding_left = px,
        _ => {}
    }
}

pub(super) fn border(
    value: &str,
    style: &mut ComputedStyle,
    parent: &ComputedStyle,
    width: f32,
    property: &str,
) {
    if !matches!(
        property,
        "border"
            | "border-width"
            | "border-style"
            | "border-top"
            | "border-right"
            | "border-bottom"
            | "border-left"
            | "border-top-width"
            | "border-right-width"
            | "border-bottom-width"
            | "border-left-width"
            | "border-top-style"
            | "border-right-style"
            | "border-bottom-style"
            | "border-left-style"
    ) {
        return;
    }
    let value = value.to_ascii_lowercase();
    let value = value.as_str();
    let border_width = |token: &str| match token {
        "thin" => Some(1.0),
        "medium" => Some(3.0),
        "thick" => Some(5.0),
        _ => length(token, LengthContext::Box, style, parent, width).filter(|n| *n >= 0.0),
    };
    let visible = |token: &str| match token {
        "none" => Some(BorderStyle::None),
        "hidden" => Some(BorderStyle::Hidden),
        "solid" => Some(BorderStyle::Solid),
        "dotted" => Some(BorderStyle::Dotted),
        "dashed" => Some(BorderStyle::Dashed),
        "double" => Some(BorderStyle::Double),
        "groove" => Some(BorderStyle::Groove),
        "ridge" => Some(BorderStyle::Ridge),
        "inset" => Some(BorderStyle::Inset),
        "outset" => Some(BorderStyle::Outset),
        _ => None,
    };
    let side = ["top", "right", "bottom", "left"]
        .iter()
        .position(|side| property.contains(side));
    let mut widths = style.border_widths;
    let mut visibility = style.border_styles;
    if property == "border-width" || property == "border-style" {
        if let Some(values) = sides(value) {
            for (i, token) in values.into_iter().enumerate() {
                if property.ends_with("width") {
                    if let Some(px) = border_width(token) {
                        widths[i] = px;
                    }
                } else if let Some(on) = visible(token) {
                    visibility[i] = on;
                }
            }
        }
    } else if !property.ends_with("color")
        && !property.starts_with("border-collapse")
        && !property.starts_with("border-spacing")
        && !property.ends_with("radius")
    {
        let shorthand = !property.ends_with("width") && !property.ends_with("style");
        let px = value.split_whitespace().find_map(border_width);
        let on = value.split_whitespace().find_map(visible);
        for i in 0..4 {
            if side.is_none_or(|side| side == i) {
                if shorthand {
                    widths[i] = px.unwrap_or(3.0);
                    visibility[i] = on.unwrap_or(BorderStyle::None);
                } else {
                    if let Some(px) = px {
                        widths[i] = px;
                    }
                    if let Some(on) = on {
                        visibility[i] = on;
                    }
                }
            }
        }
    }
    style.border_widths = widths;
    style.border_styles = visibility;
    style.borders = std::array::from_fn(|i| {
        if matches!(visibility[i], BorderStyle::None | BorderStyle::Hidden) {
            0.0
        } else {
            widths[i]
        }
    });
}
