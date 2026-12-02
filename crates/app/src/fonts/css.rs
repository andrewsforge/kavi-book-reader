//! Typed, source-qualified browser face descriptors. Names never enter raw CSS.

use super::{catalog::Family, metadata::Metadata};
use std::fmt::Write as _;

fn range(meta: &Metadata, tag: &str, fallback: f32, suffix: &str) -> String {
    meta.axis(tag).map_or_else(
        || format!("{fallback}{suffix}"),
        |axis| format!("{}{suffix} {}{suffix}", axis.min, axis.max),
    )
}

pub(super) fn declarations(families: &[Family]) -> String {
    let mut css = String::new();
    for family in families {
        for face in &family.faces {
            let meta = &face.meta;
            let weight = range(meta, "wght", f32::from(meta.effective_weight), "");
            let stretch = range(meta, "wdth", meta.width, "%");
            let style = if meta.italic {
                "italic".to_owned()
            } else if let Some(axis) = meta.axis("slnt") {
                format!("oblique {}deg {}deg", -axis.max, -axis.min)
            } else if meta.oblique {
                "oblique".to_owned()
            } else {
                "normal".to_owned()
            };
            let styles = meta.axis("ital").map_or_else(
                || vec![(style, None)],
                |axis| {
                    let mut styles = Vec::with_capacity(2);
                    if axis.min <= 0.0 && axis.max >= 0.0 {
                        styles.push(("normal".into(), Some(0.0)));
                    }
                    if axis.min <= 1.0 && axis.max >= 1.0 {
                        styles.push(("italic".into(), Some(1.0)));
                    }
                    styles
                },
            );
            for (style, ital) in styles {
                let variations = ital.map_or_else(String::new, |value| {
                    format!("font-variation-settings:'ital' {value};")
                });
                // Formatting a String cannot fail; no untrusted names or paths are interpolated.
                if writeln!(css, "@font-face{{font-family:'{}';src:url('/kavi-font/{}');font-weight:{weight};font-style:{style};font-stretch:{stretch};{variations}font-display:swap;}}", family.alias, face.resource).is_err() {
                    return String::new();
                }
            }
        }
    }
    css
}
