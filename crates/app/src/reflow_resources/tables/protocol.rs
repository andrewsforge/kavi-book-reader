//! Typed primitive and unit messages for native and compatibility table owners.

use ebook_engine::linebreak::{table_cuts, table_grid, TableGeometry};
use ebook_engine::metrics::units::UnitExtent;
use serde::{Deserialize, Serialize};

/// Actual reader typography captured with the table grid.
#[derive(Deserialize)]
pub struct Theme {
    pub(super) font_size: f32,
    pub(super) line_height: f32,
    pub(super) note_line_height: f32,
    pub(super) heading_scale: f32,
    pub(super) note_scale: f32,
    pub(super) verse_scale: f32,
    pub(super) root_size: f32,
    pub(super) body: String,
    pub(super) heading: String,
    pub(super) note: String,
    pub(super) verse: String,
}

/// One original cell's measured horizontal and decoration primitives.
#[derive(Deserialize)]
pub struct Cell {
    #[serde(flatten)]
    pub(super) edges: table_grid::CellEdges,
    pub(super) width: f32,
    pub(super) indent: f32,
    pub(super) frame: f32,
    pub(super) align: String,
}

/// Complete row bands and fixed-width cell boxes of one encountered table.
#[derive(Deserialize)]
pub struct Table {
    pub(super) element: usize,
    pub(super) width: f32,
    pub(super) height: f32,
    pub(super) rows: Vec<(f32, f32)>,
    pub(super) boxes: table_cuts::BoxMetrics,
    pub(super) cells: Vec<Cell>,
}

/// Explicit source object extent in an internally split cell.
#[derive(Deserialize)]
pub struct Object {
    pub(super) element: usize,
    pub(super) extent: UnitExtent,
}

/// Font strut and object extents requested only for a cell requiring line cuts.
#[derive(Deserialize)]
pub struct CellMetrics {
    pub(super) element: usize,
    pub(super) strut: UnitExtent,
    pub(super) objects: Vec<Object>,
}

/// Correlated reply to one bounded native complete-unit request.
#[derive(Deserialize)]
pub struct Metrics {
    pub(super) sequence: String,
    pub(super) extents: Vec<UnitExtent>,
    pub(super) cells: Vec<CellMetrics>,
}

/// Compatibility request, also accepted directly from the native measurement response.
#[derive(Deserialize)]
#[serde(tag = "phase", rename_all = "snake_case")]
pub enum Request {
    /// Release a superseded compatibility operation.
    Cancel,
    /// Accept original table primitives and decide which groups require lines.
    Prepare {
        theme: Theme,
        width: f32,
        tables: Vec<Table>,
    },
    /// Accept only the outstanding complete-unit and cell metric demand.
    Metrics { reply: Metrics },
}

/// One complete native text fragment measured in its original cell context.
#[derive(Clone, Serialize)]
pub struct Unit {
    pub(super) cell: usize,
    pub(super) html: String,
}

/// Final geometry and occupancy applied with page publication.
#[derive(Clone, Serialize)]
pub struct Resolved {
    /// Native row/column occupancy from the immutable source.
    pub grid: table_grid::Grid,
    /// Native source cuts and measured complete-group geometry.
    pub geometry: TableGeometry,
}

/// A bounded metric demand or complete native table models.
#[derive(Serialize)]
#[serde(tag = "phase", rename_all = "snake_case")]
pub enum Reply {
    /// JS measures these complete units and only the named cell primitives.
    Metrics {
        sequence: String,
        inputs: Vec<Unit>,
        cells: Vec<usize>,
    },
    /// Geometry stays in Rust; presentation models travel with native pages.
    Complete { tables: Vec<Resolved> },
}
