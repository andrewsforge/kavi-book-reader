//! Browser-measured table grids and source-addressed continuation units.

pub mod cells;
pub mod cuts;
mod flow;
pub mod grid;
mod part;

pub use flow::TableLine;
pub(in crate::linebreak) use flow::{append, emit};
pub use part::TablePart;

/// A complete table's measured grid and its legal source-addressed flow units.
#[derive(Clone, Debug, PartialEq, serde::Deserialize, serde::Serialize)]
pub struct TableGeometry {
    /// Flattened body block index.
    pub block: u32,
    /// First descendant atom: the first row marker, or the empty table terminal.
    pub atom: u32,
    /// Exclusive end of the table's source atom span.
    pub end: u32,
    /// Actual table border-box width in CSS pixels.
    pub width: f32,
    /// Actual complete table border-box height in CSS pixels.
    pub height: f32,
    /// Computed top margin, independent of adjacent collapsed margins.
    pub margin_top: f32,
    /// Computed bottom margin, independent of adjacent collapsed margins.
    pub margin_bottom: f32,
    /// Row bands `(top, height)` relative to the complete table border box.
    pub rows: Vec<(f32, f32)>,
    /// Fixed column widths shared by all page fragments.
    pub columns: Vec<f32>,
    /// Border-box height outside the row bands, charged once per fragment.
    pub frame: f32,
    /// Contiguous source ranges covering this table exactly once.
    pub parts: Vec<TablePart>,
}

impl TableGeometry {
    /// Height occupied by the complete table, including its own margins.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    #[must_use]
    pub fn occupied_height(&self) -> f32 {
        self.height + self.margin_top + self.margin_bottom
    }

    /// Whether the grid is finite and progressing units cover the entire source span.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    #[must_use]
    pub fn is_valid(&self) -> bool {
        [
            self.width,
            self.height,
            self.margin_top,
            self.margin_bottom,
            self.frame,
        ]
        .iter()
        .all(|value| value.is_finite())
            && self.width >= 0.0
            && self.height >= 0.0
            && self.frame >= 0.0
            && self.occupied_height().is_finite()
            && self.occupied_height() >= 0.0
            && self
                .columns
                .iter()
                .all(|width| width.is_finite() && *width >= 0.0)
            && self.rows.iter().all(|&(top, height)| {
                top.is_finite()
                    && height.is_finite()
                    && top >= 0.0
                    && height >= 0.0
                    && top + height <= self.height + 1.0
            })
            && self.rows.windows(2).all(|rows| rows[0].0 <= rows[1].0)
            && self
                .parts
                .first()
                .is_some_and(|part| part.start == self.atom)
            && self.parts.last().is_some_and(|part| part.end == self.end)
            && self.parts.iter().all(TablePart::is_valid)
            && self
                .parts
                .windows(2)
                .all(|parts| parts[0].end == parts[1].start)
            && self.parts.iter().all(|part| {
                let occupied =
                    part.height + part.repeat + self.frame + self.margin_top + self.margin_bottom;
                occupied.is_finite() && occupied >= 0.0
            })
    }
}

pub(super) type TableMap<'a> = std::collections::BTreeMap<(u32, u32), &'a TableGeometry>;
