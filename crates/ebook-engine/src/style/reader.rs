//! Reader role recipes and encounter-local effective styles.
//!
//! These sheets are used by both the native cascade and the browser. Author
//! sheets retain the existing sanitizer and fragment scope.

pub(crate) mod defaults;

use std::fmt::Write as _;

use super::cascade::{Cascade, NodeKey};
use super::computed::{compute, ComputedStyle, StyleDiag};

/// Geometry and inline defaults for semantic reader content.
pub const BASE_CSS: &str = include_str!("reader.css");
/// Footer geometry, separate from the scroll appendix's margins.
pub const FOOT_CSS: &str = "\
.kavi-foot { margin-top: auto; border-top: 1px solid; padding-top: .5rem; text-align: justify; }\n\
.kavi-foot .note { margin: 0 0 .5rem; text-indent: 0; }\n\
.kavi-foot p { margin: 0 0 .15rem; text-indent: 0; }\n\
.kavi-foot .note-num { font-weight: 400; }\n";
/// Default document-root size for callers without a browser measurement.
pub const DEFAULT_ROOT_SIZE: f32 = 16.0;
/// Monospace stack already used by the reader; no font registration is involved.
pub const CODE_FAMILY: &str = "\"DejaVu Sans Mono\", \"Courier New\", monospace";

/// Reader typography inputs; colors deliberately have no representation here.
#[derive(Clone, Copy, Debug)]
pub struct ReaderStyle {
    /// Body font size in CSS pixels.
    pub font_size: f32,
    /// Unitless body/verse line spacing.
    pub line_height: f32,
    /// Independent unitless note line spacing.
    pub note_line_height: f32,
    /// Component scale factors relative to body size.
    pub heading_scale: f32,
    pub note_scale: f32,
    pub verse_scale: f32,
    /// Actual document-root size for rem conversion.
    pub root_size: f32,
}

impl ReaderStyle {
    /// Root used by both standard roles and author style resolution.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    #[must_use]
    pub fn root(self) -> ComputedStyle {
        ComputedStyle {
            root_font_size: self.root_size,
            ..ComputedStyle::root(self.font_size, self.font_size * self.line_height)
        }
    }

    /// Theme declarations layered between reader defaults and author sheets.
    /// Family names are supplied by the existing user/system font selection.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    #[must_use]
    pub fn theme_css(self, heading: &str, verse: &str, note: &str) -> String {
        let mut css = format!("body {{ line-height: {}; }}\n", self.line_height);
        for level in 1..=6 {
            let factor = heading_size(1.0, self.heading_scale, level);
            let _ = writeln!(
                css,
                "h{level} {{ font-size: {factor}em; font-family: {heading}; }}"
            );
        }
        let _ = writeln!(
            css,
            "p.verse {{ font-size: {}em; font-family: {verse}; }}",
            self.verse_scale
        );
        let _ = writeln!(
            css,
            ".notes, .kavi-foot {{ font-size: {}em; font-family: {note}; line-height: {}; }}",
            self.note_scale, self.note_line_height
        );
        css
    }
}

/// Standard heading size, shared by role requests and CSS generation.
#[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument)]
#[must_use]
pub fn heading_size(base: f32, scale: f32, level: u8) -> f32 {
    let factor = match level.clamp(1, 6) {
        1 => 1.06,
        2 => 1.0,
        3 => 0.94,
        4 => 0.88,
        5 => 0.82,
        _ => 0.76,
    };
    base * scale * factor
}

/// Scope the shared recipes without changing their selector specificity.
///
/// The footer receives the same inline defaults, but its own paragraph spacing.
/// The trusted recipe sheet contains only flat rules without braces in values.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
#[must_use]
pub fn browser_css() -> String {
    let mut out = String::new();
    for rule in BASE_CSS.split('}').filter(|rule| !rule.trim().is_empty()) {
        let Some((selectors, body)) = rule.split_once('{') else {
            continue;
        };
        let scoped: Vec<_> = selectors
            .split(',')
            .map(|selector| format!(":where(.page, .kavi-foot) {}", selector.trim()))
            .collect();
        let _ = writeln!(out, "{} {{{body}}}", scoped.join(", "));
    }
    // Dynamic values retain the existing CSS custom properties and cascade order.
    for level in 1..=6 {
        let factor = heading_size(1.0, 1.0, level);
        let _ = writeln!(out, ":where(.page) h{level} {{ font-size: calc({factor}em * var(--scale-heading) / 100); font-family: var(--font-heading); }}");
    }
    out.push_str(":where(.page) p.verse { font-size: calc(1em * var(--scale-verse) / 100); font-family: var(--font-verse); }\n");
    out.push_str(":where(.page) .notes, .kavi-foot { font-size: calc(1em * var(--scale-note) / 100); font-family: var(--font-note); line-height: var(--note-line-height, 1.62); }\n");
    out.push_str(FOOT_CSS);
    out
}

/// A cascade query for one encountered semantic element and its actual ancestors.
/// Querying one chain never walks unrelated chapters or collects their faces.
pub struct Resolver<'a> {
    cascade: Cascade<'a>,
    root: ComputedStyle,
    /// Family identities and unsupported-value diagnostics for this layout.
    pub diagnostics: StyleDiag,
}

impl<'a> Resolver<'a> {
    /// `sheets` contains shared defaults, theme and sanitized author sheets in order.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    #[must_use]
    pub fn new(sheets: &[&'a str], root: ComputedStyle, body_family: &str) -> Self {
        let mut diagnostics = StyleDiag::new();
        body_family.clone_into(&mut diagnostics.families[0]);
        Self {
            cascade: Cascade::parse(sheets),
            root,
            diagnostics,
        }
    }

    /// Resolve one chain, carrying font inheritance and nested box widths.
    /// The caller supplies semantic ancestors, not a whole-document CSS inventory.
    /// `textual` identifies non-whitespace content in the queried element.
    /// Semantic attributes such as `TableCell::align` override the returned CSS fields.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    #[must_use]
    pub fn resolve(
        &mut self,
        chain: &[NodeKey<'_>],
        mut width: f32,
        textual: bool,
    ) -> ComputedStyle {
        let mut parent = self.root;
        for end in 1..=chain.len() {
            let declarations = self.cascade.declarations(&chain[..end]);
            parent = compute(
                &declarations,
                &parent,
                width,
                textual && end == chain.len(),
                &mut self.diagnostics,
            );
            width = (width - parent.horizontal_inset()).max(0.0);
            if let Some(fraction) = parent.max_width_fraction {
                width *= fraction;
            }
        }
        parent
    }

    /// The exact face of an already resolved element, including its own spacing.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    #[must_use]
    pub fn face(&self, style: &ComputedStyle) -> crate::linebreak::FaceReq {
        crate::linebreak::FaceReq {
            family: self.diagnostics.families[usize::from(style.font_family)].clone(),
            family_idx: style.font_family,
            size: style.font_size,
            weight: style.weight,
            italic: style.italic,
            line_height: style.line_height / style.font_size,
            glyphs: None,
            line_box: true,
        }
    }
}
