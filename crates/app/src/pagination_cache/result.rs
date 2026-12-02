//! One completed native result: addressed pages and the measured inputs they
//! were calculated from.
//!
//! The record holds source addresses, heights and measured values only; it never
//! stores source text, page HTML or process-local source/request identities, so a
//! reopened book rebinds it to the current owner before any delivery.

use crate::settings::Settings;
use ebook_engine::linebreak::TableGeometry;
use ebook_engine::paginate::Page;
use std::hash::{Hash, Hasher};

/// Key of one completed native result.
///
/// It captures the canonical source path, observed mtime and byte size, the
/// renderer version, every typography setting that reaches native layout and the
/// exact canonical column width/height and document-root size.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
#[must_use]
pub fn native_key(
    path: &str,
    mtime: u64,
    size: u64,
    families: &[String; 4],
    settings: &Settings,
    geometry: [f32; 3],
) -> String {
    let families = serde_json::json!(families);
    let mut outer = std::collections::hash_map::DefaultHasher::new();
    (
        settings.paged,
        settings.header_scale,
        settings.margin_left,
        settings.margin_right,
        settings.margin_top,
        settings.margin_bottom,
        settings.gutter,
    )
        .hash(&mut outer);
    format!(
        "native|v{ver}|{path}|{mtime}|{size}|{families}|{}|{}|{}|{}-{}-{}|{}|{:x}|{:x}|{:x}|fonts:{}|outer:{:x}",
        settings.size_body,
        settings.line_height,
        settings.note_line_height,
        settings.scale_heading,
        settings.scale_note,
        settings.scale_verse,
        settings.two_col,
        geometry[0].to_bits(),
        geometry[1].to_bits(),
        geometry[2].to_bits(),
        crate::fonts::revision(),
        outer.finish(),
        ver = ebook_engine::linebreak::LAYOUT_VERSION,
    )
}

/// Fitted geometry of one measured image occurrence: note, semantic element,
/// advance and the extents above/below the baseline.
type ImageRecord = (Option<u32>, usize, f32, f32, f32);

/// Every measured input of one completed result: the document root size, the
/// order-independent digests of all complete-unit extents and paragraph struts,
/// the image occurrences and the measured table geometry.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Measured {
    /// Measured document-root font size.
    pub root_size: f32,
    /// Number of distinct measured units.
    pub units: usize,
    /// Digest of the measured units and their extents.
    pub unit_digest: u64,
    /// Digest of the paragraph struts and the footer overhead.
    pub strut_digest: u64,
    /// Measured image occurrences in (note, element) order.
    pub images: Vec<ImageRecord>,
    /// Measured tables in element order.
    pub tables: Vec<TableGeometry>,
}

impl Measured {
    /// Stable identity of these measurements for the saved layout signature.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    #[must_use]
    pub fn identity(&self) -> u64 {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        serde_json::to_string(self)
            .unwrap_or_default()
            .hash(&mut hasher);
        hasher.finish()
    }

    fn is_valid(&self) -> bool {
        self.root_size.is_finite() && self.root_size > 0.0
    }
}

/// A completed native result, written once after body/carry EOF.
#[derive(serde::Serialize, serde::Deserialize)]
pub struct Completed {
    /// Addressed pages in allocation order, including footer-only pages with
    /// their note fragments and occurrences.
    pub pages: Vec<Page>,
    /// Measured inputs every page was calculated from.
    pub measured: Measured,
}

impl Completed {
    /// Structural validity of a decoded record, independent of the current
    /// source: consecutive pages cover the flow lines from zero in order.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    #[must_use]
    pub fn is_valid(&self) -> bool {
        !self.pages.is_empty()
            && self.pages.first().is_some_and(|page| page.first_line == 0)
            && self
                .pages
                .windows(2)
                .all(|pair| pair[0].last_line == pair[1].first_line)
            && self
                .pages
                .iter()
                .enumerate()
                .all(|(index, page)| page.index == index)
            && self
                .pages
                .windows(2)
                .all(|pair| pair[0].source.start <= pair[1].source.start)
            && self.measured.is_valid()
    }
}
