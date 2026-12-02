//! Inline geometry declarations for resolved measurement/output elements.

use std::fmt::Write as _;

use super::{ComputedStyle, VerticalAlign};
use crate::style::TextAlign;

impl ComputedStyle {
    /// Serialize resolved geometry as inline important declarations.
    ///
    /// Apply this to each generated semantic element, not a whole-source wrapper.
    /// Author paint remains available, but neither reader nor author selectors can
    /// replace resolved geometry. The HTML emitter must still escape this attribute.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    #[must_use]
    pub fn geometry_css(&self, family: &str) -> String {
        let mut css = String::new();
        let mut property = |name: &str, value: &str| {
            let _ = write!(css, "{name}:{value}!important;");
        };
        property("font-family", family);
        property("font-size", &format!("{}px", self.font_size));
        property("font-weight", &self.weight.to_string());
        property("font-style", if self.italic { "italic" } else { "normal" });
        property("line-height", &format!("{}px", self.line_height));
        property("text-indent", &format!("{}px", self.text_indent));
        property(
            "text-align",
            match self.align {
                TextAlign::Justify => "justify",
                TextAlign::Left => "left",
                TextAlign::Start => "start",
                TextAlign::Right => "right",
                TextAlign::End => "end",
                TextAlign::Center => "center",
            },
        );
        let margins = [
            self.margin_top,
            self.margin_right,
            self.margin_bottom,
            self.margin_left,
        ];
        let margins: [String; 4] = std::array::from_fn(|i| {
            if self.margin_auto[i] {
                "auto".to_owned()
            } else {
                format!("{}px", margins[i])
            }
        });
        property("margin", &margins.join(" "));
        property(
            "padding",
            &format!(
                "{}px {}px {}px {}px",
                self.padding_top, self.padding_right, self.padding_bottom, self.padding_left
            ),
        );
        property(
            "border-width",
            &format!(
                "{}px {}px {}px {}px",
                self.borders[0], self.borders[1], self.borders[2], self.borders[3]
            ),
        );
        property(
            "border-style",
            &self.border_styles.map(super::BorderStyle::css).join(" "),
        );
        let vertical = match self.vertical_align {
            VerticalAlign::Baseline => "baseline".to_owned(),
            VerticalAlign::Sub => "sub".to_owned(),
            VerticalAlign::Super => "super".to_owned(),
            VerticalAlign::Middle => "middle".to_owned(),
            VerticalAlign::Offset(px) => format!("{px}px"),
        };
        property("vertical-align", &vertical);
        property(
            "break-before",
            if self.break_before { "page" } else { "auto" },
        );
        property(
            "break-after",
            if self.break_after { "page" } else { "auto" },
        );
        property(
            "break-inside",
            if self.break_inside_avoid {
                "avoid"
            } else {
                "auto"
            },
        );
        if let Some(height) = self.height {
            property("height", &format!("{height}px"));
        }
        if let Some(fraction) = self.max_width_fraction {
            property("max-width", &format!("{}%", fraction * 100.0));
        }
        css
    }
}
