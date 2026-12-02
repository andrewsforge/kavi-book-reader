//! Font metrics measured in the webview (canvas `measureText`).
//!
//! The project has no font engines of its own: the only source of truth about
//! glyph widths is the renderer itself (the webview). The application measures the
//! table once per (family, size) and passes it here. The hot path is as in crengine
//! (`lvfnt`): a dense advance array + prefix summing; word width is computed by
//! addition, without hashing or allocations.

pub mod units;

use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};

/// Upper bound of the dense table: ASCII + Cyrillic + basic punctuation.
const DENSE_LIMIT: usize = 0x500;

/// The existing dense measurement alphabet for compatibility glyph tables.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
#[must_use]
pub fn glyph_set() -> String {
    (0x20..0x7F_u32)
        .chain(0x400..0x460)
        .filter_map(char::from_u32)
        .chain("«»—–…“”’‘№".chars())
        .collect()
}

/// Metrics table for a single typeface.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct FaceMetrics {
    /// Glyph advances for codes `< 0x500`; `0.0` means not measured (fallback).
    dense: Vec<f32>,
    /// Measured glyphs outside the dense table (dashes, guillemets, №, …):
    /// they ARE present in the measured set, but their codes are above
    /// `DENSE_LIMIT` — previously they fell back to the average (a dash 25px wide
    /// was counted as ~12px: every line of dialogue was "narrower" in the model
    /// than in fact — clipping the bottom line, T-009).
    #[serde(default)]
    ext: Vec<(char, f32)>,
    /// Average advance for characters outside the table.
    pub fallback: f32,
    #[serde(skip)]
    partial: bool,
    #[serde(skip)]
    sparse_miss: AtomicBool,
}

impl Clone for FaceMetrics {
    fn clone(&self) -> Self {
        Self {
            dense: self.dense.clone(),
            ext: self.ext.clone(),
            fallback: self.fallback,
            partial: self.partial,
            // Observations belong to the consumer, not to the copied measurements.
            sparse_miss: AtomicBool::new(false),
        }
    }
}

impl FaceMetrics {
    /// Build the table from "glyph string + their widths" pairs (the webview's response).
    #[must_use]
    pub fn from_pairs(chars: &str, widths: &[f32], fallback: f32) -> Self {
        let mut dense = vec![0.0_f32; DENSE_LIMIT];
        let mut ext = Vec::new();
        for (c, w) in chars.chars().zip(widths) {
            let code = c as usize;
            if code < DENSE_LIMIT {
                dense[code] = *w;
            } else {
                ext.push((c, *w));
            }
        }
        Self {
            dense,
            ext,
            fallback,
            partial: chars.chars().count() < glyph_set().chars().count(),
            sparse_miss: AtomicBool::new(false),
        }
    }

    /// Advance of a single glyph.
    #[inline]
    #[must_use]
    pub fn advance(&self, c: char) -> f32 {
        if let Some(&w) = self.dense.get(c as usize) {
            if w > 0.0 {
                return w;
            }
        }
        // Measured glyphs above the dense table (a handful — linear scan).
        for &(ec, ew) in &self.ext {
            if ec == c {
                return ew;
            }
        }
        if self.partial {
            self.sparse_miss.store(true, Ordering::Relaxed);
            #[cfg(all(debug_assertions, feature = "trace_logs"))]
            tracing::trace!(
                code = u32::from(c),
                fallback = self.fallback,
                "Sparse glyph fallback"
            );
        }
        self.fallback
    }

    /// Text width as the sum of glyph advances.
    #[inline]
    #[must_use]
    pub fn text_width(&self, text: &str) -> f32 {
        text.chars().map(|c| self.advance(c)).sum()
    }
}

/// Exact table for a measured combination: a style-family index or a reserved
/// reader-role index (0 is the theme's base stack).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ExtraFace {
    pub family: u16,
    /// Requested size in CSS pixels.
    pub size: f32,
    /// Resolved CSS font weight, including heading weight 600.
    pub weight: u16,
    pub italic: bool,
    pub face: FaceMetrics,
    /// Space width for this combination, px.
    pub space: f32,
    /// Measured line step for this face and its requested line spacing, px.
    #[serde(default)]
    pub line_height: f32,
    /// Requested CSS line-height multiplier; zero denotes a legacy supplied table.
    #[serde(default)]
    pub css_line_height: f32,
}

/// The full set of metrics for layout: typefaces + the line's vertical step.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct FontMetrics {
    pub regular: FaceMetrics,
    pub bold: FaceMetrics,
    pub italic: FaceMetrics,
    /// Line height of the base size, px.
    pub line_height: f32,
    /// Space width of the base typeface, px.
    pub space: f32,
    /// Base measured size, px (advance scales ∝ size).
    pub base_size: f32,
    /// Exact tables for author-defined combinations (the cap is set at measurement, T-005).
    pub extra: Vec<ExtraFace>,
}

impl FontMetrics {
    /// Whether an exact sparse table missed a lookup during this calculation.
    pub(crate) fn sparse_fallback_used(&self) -> bool {
        [&self.regular, &self.bold, &self.italic]
            .into_iter()
            .chain(self.extra.iter().map(|face| &face.face))
            .any(|face| face.sparse_miss.load(Ordering::Relaxed))
    }

    /// Metrics for a given typeface.
    #[must_use]
    pub const fn face(&self, bold: bool, italic: bool) -> &FaceMetrics {
        match (bold, italic) {
            (true, _) => &self.bold,
            (false, true) => &self.italic,
            (false, false) => &self.regular,
        }
    }

    /// Prefer the measured weight and nearest size within the same family/style.
    /// If that weight is absent, keep the family's nearest measured weight before
    /// falling back to body metrics. Exact base body faces outrank other weights.
    /// Returns the table, advance scale, and unscaled space width.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    #[must_use]
    pub fn face_for(
        &self,
        family: u16,
        size: f32,
        weight: u16,
        italic: bool,
    ) -> (&FaceMetrics, f32, f32) {
        if let Some(e) = self.extra_face(family, size, weight, italic) {
            return (&e.face, size / e.size, e.space);
        }
        let base = if self.base_size > 0.0 {
            self.base_size
        } else {
            1.0
        };
        (self.face(weight >= 600, italic), size / base, self.space)
    }

    /// Measured standard-role step, whose face has one role-specific spacing.
    /// Authored paragraphs select by CSS spacing in the styled walker.
    /// Synthetic callers retain their supplied formula.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    #[must_use]
    pub fn line_step(
        &self,
        family: u16,
        size: f32,
        weight: u16,
        italic: bool,
        fallback: f32,
    ) -> f32 {
        self.extra_face(family, size, weight, italic)
            .filter(|face| face.line_height > 0.0)
            .map_or(fallback, |face| face.line_height * size / face.size)
    }

    fn extra_face(&self, family: u16, size: f32, weight: u16, italic: bool) -> Option<&ExtraFace> {
        let base_exact =
            family == 0 && matches!((weight, italic), (400 | 700, false) | (400, true));
        if base_exact && size.to_bits() == self.base_size.to_bits() {
            return None;
        }
        let mut best: Option<&ExtraFace> = None;
        for face in &self.extra {
            if face.family != family
                || face.italic != italic
                || (base_exact && face.weight != weight)
            {
                continue;
            }
            if best.is_none_or(|previous| {
                let distance = face.weight.abs_diff(weight);
                let old_distance = previous.weight.abs_diff(weight);
                distance < old_distance
                    || (distance == old_distance
                        && (face.size - size).abs() < (previous.size - size).abs())
            }) {
                best = Some(face);
            }
        }
        best
    }

    /// Synthetic metrics for benchmarks/tests outside the webview:
    /// average glyph width `0.5em`, space `0.27em`.
    #[must_use]
    pub fn synthetic(font_size: f32, line_height: f32) -> Self {
        let face = FaceMetrics {
            dense: Vec::new(),
            ext: Vec::new(),
            fallback: font_size * 0.5,
            partial: false,
            sparse_miss: AtomicBool::new(false),
        };
        Self {
            regular: face.clone(),
            bold: face.clone(),
            italic: face,
            line_height,
            space: font_size * 0.27,
            base_size: font_size,
            extra: Vec::new(),
        }
    }
}
