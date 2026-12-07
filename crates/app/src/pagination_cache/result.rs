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
    environment: Option<&str>,
) -> String {
    use sha2::{Digest as _, Sha256};
    let version = ebook_engine::linebreak::LAYOUT_VERSION;
    // Length-delimited JSON fields avoid ambiguous concatenation; no source path is logged.
    let identity = serde_json::json!([
        version,
        path,
        mtime,
        size,
        families,
        geometry.map(f32::to_bits),
        crate::fonts::revision(),
        crate::fonts::snapshot_inventory(),
        environment,
        settings.paged,
        settings.two_col,
        settings.size_body,
        settings.line_height,
        settings.note_line_height,
        settings.scale_heading,
        settings.scale_note,
        settings.scale_verse,
        settings.header_scale,
        settings.margin_left,
        settings.margin_right,
        settings.margin_top,
        settings.margin_bottom,
        settings.gutter
    ]);
    format!(
        "native|v{version}|{:x}",
        Sha256::digest(identity.to_string().as_bytes())
    )
}

/// Fitted geometry of one measured image occurrence: note, semantic element,
/// advance and the extents above/below the baseline.
type ImageRecord = (Option<u32>, usize, f32, f32, f32);

/// Coordinates and numeric witness of one current-source table. No link or note text is retained.
pub type TableRecord = (u32, u32, [u8; 32]);

/// Bind all geometry and actual note destinations without serializing source-originated hrefs.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
#[must_use]
pub fn table_record(
    table: &TableGeometry,
    notes: &std::collections::HashMap<&str, u32>,
) -> TableRecord {
    use sha2::{Digest as _, Sha256};
    let mut digest = Sha256::new();
    digest.update(table.end.to_le_bytes());
    for value in [
        table.width,
        table.height,
        table.margin_top,
        table.margin_bottom,
        table.frame,
    ] {
        digest.update(value.to_bits().to_le_bytes());
    }
    digest.update(table.rows.len().to_le_bytes());
    for (top, height) in &table.rows {
        digest.update(top.to_bits().to_le_bytes());
        digest.update(height.to_bits().to_le_bytes());
    }
    digest.update(table.columns.len().to_le_bytes());
    for width in &table.columns {
        digest.update(width.to_bits().to_le_bytes());
    }
    digest.update(table.parts.len().to_le_bytes());
    for part in &table.parts {
        digest.update(part.start.to_le_bytes());
        digest.update(part.end.to_le_bytes());
        digest.update(part.height.to_bits().to_le_bytes());
        digest.update(part.repeat.to_bits().to_le_bytes());
        digest.update(part.notes.len().to_le_bytes());
        for note in &part.notes {
            let ordinal = notes.get(note.as_str()).map_or(0, |id| u64::from(*id) + 1);
            digest.update(ordinal.to_le_bytes());
        }
    }
    (table.block, table.atom, digest.finalize().into())
}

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
    pub tables: Vec<TableRecord>,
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
    /// Numeric reconstruction facts, only when the owner could capture a complete snapshot.
    pub(crate) recipe: Option<super::snapshot::Recipe>,
    /// A separate admission mode requiring live proof before using the recipe.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) residual: Option<super::snapshot::residual::Witness>,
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
            && self
                .recipe
                .as_ref()
                .is_none_or(|recipe| recipe.valid(&self.pages))
            && self
                .residual
                .as_ref()
                .is_none_or(|witness| self.recipe.is_some() && witness.valid(&self.measured))
    }
}
