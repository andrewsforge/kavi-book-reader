//! Source-owned table occupancy with browser-measured horizontal edges.

use crate::source::{Scope, SourceIndex, SourceRange};

/// Horizontal primitive of one original cell, in table-local CSS pixels.
#[derive(Clone, Debug, serde::Deserialize)]
pub struct CellEdges {
    /// The original indexed td/th element.
    pub element: usize,
    /// Border-box left and right edges relative to the measured table.
    pub left: f32,
    pub right: f32,
}

/// Native placement of a source cell; repeated headers never create new cells.
#[derive(Clone, Debug)]
pub struct Cell {
    /// The original indexed td/th element.
    pub element: usize,
    /// First source row and exclusive end of its clipped row span.
    pub row: usize,
    pub last: usize,
    /// First occupied column and number of occupied columns.
    pub col: usize,
    pub span: usize,
    /// Original source coverage, including empty-cell terminals.
    pub source: SourceRange,
}

impl serde::Serialize for Cell {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct as _;
        let mut value = serializer.serialize_struct("Cell", 7)?;
        value.serialize_field("element", &self.element)?;
        value.serialize_field("row", &self.row)?;
        value.serialize_field("last", &self.last)?;
        value.serialize_field("col", &self.col)?;
        value.serialize_field("span", &self.span)?;
        value.serialize_field("first", &self.source.start.atom)?;
        value.serialize_field("end", &self.source.end.atom)?;
        value.end()
    }
}

/// Original row and its source coverage.
#[derive(Clone, Debug, serde::Serialize)]
pub struct Row {
    /// The original indexed tr element.
    pub element: usize,
    /// First and exclusive-last descendant atom, including the row marker.
    pub first: u32,
    pub end: u32,
    /// Indices of cells starting in this row.
    pub cells: Vec<usize>,
}

/// A connected group of rows which must retain rowspan continuity.
#[derive(Clone, Copy, Debug, serde::Serialize)]
pub struct Group {
    /// First row and exclusive last row.
    pub first: usize,
    pub end: usize,
}

/// Native occupancy and fixed column widths for one encountered table.
#[derive(Clone, Debug, serde::Serialize)]
pub struct Grid {
    /// Original indexed table element.
    pub element: usize,
    /// Original table coverage.
    #[serde(skip)]
    pub source: SourceRange,
    /// Source rows, cells and connected rowspan groups.
    pub rows: Vec<Row>,
    pub cells: Vec<Cell>,
    pub groups: Vec<Group>,
    /// Browser-derived column widths retained for the entire revision.
    pub columns: Vec<f32>,
    /// Complete nonempty header rows before the first body row.
    pub header_rows: usize,
}

/// Invalid source placement or inconsistent browser geometry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// An indexed element or source range does not belong to the table.
    Source,
    /// Cell order or measured edges are incomplete or non-finite.
    Geometry,
    /// A cell span cannot be represented safely.
    Span,
}

impl std::fmt::Display for Error {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::Source => "Invalid table source coverage",
            Self::Geometry => "Invalid measured table grid",
            Self::Span => "Invalid table cell span",
        })
    }
}
impl std::error::Error for Error {}

impl Grid {
    /// Resolve only this table's indexed rows/cells and their measured edges.
    ///
    /// Work is linear in source cells and their occupied column spans. Interior
    /// edges hidden entirely by colspans are interpolated between measured edges;
    /// browser horizontal layout remains the source of available cell widths.
    ///
    /// # Errors
    /// Rejects foreign source elements, missing cells and invalid dimensions.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn new(index: &SourceIndex, element: usize, measured: &[CellEdges]) -> Result<Self, Error> {
        if index
            .elements
            .get(element)
            .is_none_or(|node| node.tag != "table")
        {
            return Err(Error::Source);
        }
        let source = index.element_range(element).ok_or(Error::Source)?;
        if source.start.scope != Scope::Body
            || source.end.scope != source.start.scope
            || source.end.block != source.start.block
        {
            return Err(Error::Source);
        }
        let mut rows = source_rows(index, element)?;
        let (cells, column_count) = place_cells(index, element, source, &mut rows, measured)?;
        let columns = measured_columns(&cells, measured, column_count)?;
        let header_rows = header_rows(index, &rows, &cells, source)?;
        let mut groups = Vec::with_capacity(rows.len());
        let mut first = 0;
        while first < rows.len() {
            let mut end = first + 1;
            let mut row = first;
            while row < end {
                for &cell in &rows[row].cells {
                    end = end.max(cells[cell].last);
                }
                row += 1;
            }
            groups.push(Group { first, end });
            first = end;
        }
        #[cfg(all(debug_assertions, feature = "trace_logs"))]
        tracing::trace!(
            element,
            rows = rows.len(),
            cells = cells.len(),
            columns = columns.len(),
            groups = groups.len(),
            header_rows,
            "Native table grid resolved"
        );
        Ok(Self {
            element,
            source,
            rows,
            cells,
            groups,
            columns,
            header_rows,
        })
    }
}

fn source_rows(index: &SourceIndex, element: usize) -> Result<Vec<Row>, Error> {
    let mut rows = Vec::new();
    for (node, record) in index.elements.iter().enumerate().skip(element + 1) {
        if record.parent.is_none_or(|parent| parent < element) {
            break;
        }
        if record.tag == "tr" && record.parent == Some(element) {
            let range = index.element_range(node).ok_or(Error::Source)?;
            rows.push(Row {
                element: node,
                first: range.start.atom,
                end: range.end.atom,
                cells: Vec::new(),
            });
        }
    }
    Ok(rows)
}

fn measured_columns(
    cells: &[Cell],
    measured: &[CellEdges],
    count: usize,
) -> Result<Vec<f32>, Error> {
    let mut edges = vec![None; count + 1];
    let origin = measured
        .iter()
        .map(|cell| cell.left)
        .reduce(f32::min)
        .unwrap_or(0.0);
    for (cell, bounds) in cells.iter().zip(measured) {
        edges[cell.col] = Some(bounds.left - origin);
        edges[cell.col + cell.span] = Some(bounds.right - origin);
    }
    let mut columns = Vec::with_capacity(count);
    let mut first = 0;
    while first < count {
        let left = edges[first].ok_or(Error::Geometry)?;
        let end = (first + 1..edges.len())
            .find(|&next| edges[next].is_some())
            .ok_or(Error::Geometry)?;
        let right = edges[end].ok_or(Error::Geometry)?;
        if right < left {
            return Err(Error::Geometry);
        }
        let count = u32::try_from(end - first).map_err(|_| Error::Span)?;
        #[allow(
            clippy::cast_precision_loss,
            reason = "HTML table span counts fit CSS geometry"
        )]
        let width = (right - left) / count as f32;
        columns.resize(end, width);
        first = end;
    }
    Ok(columns)
}

fn header_rows(
    index: &SourceIndex,
    rows: &[Row],
    cells: &[Cell],
    source: SourceRange,
) -> Result<usize, Error> {
    let block = index
        .block_index(source.start.scope, source.start.block)
        .ok_or(Error::Source)?;
    let atoms = index.atoms(block).ok_or(Error::Source)?;
    Ok(rows
        .iter()
        .take_while(|row| {
            let image = index
                .images
                .get(
                    index
                        .images
                        .partition_point(|image| image.element <= row.element),
                )
                .and_then(|image| index.element_range(image.element))
                .is_some_and(|range| {
                    range.start.scope == source.start.scope
                        && range.start.block == source.start.block
                        && range.start.atom >= row.first
                        && range.start.atom < row.end
                });
            !row.cells.is_empty()
                && row
                    .cells
                    .iter()
                    .all(|&cell| index.elements[cells[cell].element].tag == "th")
                && (image
                    || atoms
                        .get(row.first as usize..row.end as usize)
                        .is_some_and(|atoms| {
                            atoms
                                .iter()
                                .any(|atom| !index.text[atom.text.clone()].trim().is_empty())
                        }))
        })
        .count())
}

fn place_cells(
    index: &SourceIndex,
    element: usize,
    source: SourceRange,
    rows: &mut [Row],
    measured: &[CellEdges],
) -> Result<(Vec<Cell>, usize), Error> {
    let first = index
        .table_cells
        .partition_point(|cell| cell.element < element);
    let records = index.table_cells[first..]
        .iter()
        .take_while(|cell| cell.table == element);
    let mut cells = Vec::with_capacity(measured.len());
    let mut occupied = Vec::<usize>::new();
    let mut row = 0;
    let mut column = 0;
    for (position, record) in records.enumerate() {
        let edges = measured.get(position).ok_or(Error::Geometry)?;
        if edges.element != record.element
            || !edges.left.is_finite()
            || !edges.right.is_finite()
            || edges.right < edges.left
        {
            return Err(Error::Geometry);
        }
        while rows
            .get(row)
            .is_some_and(|value| value.element != record.row)
        {
            row += 1;
            column = 0;
        }
        let last = row
            .checked_add(usize::from(record.rowspan))
            .ok_or(Error::Span)?
            .min(rows.len());
        if row >= last {
            return Err(Error::Source);
        }
        while occupied.get(column).is_some_and(|end| *end > row) {
            column += 1;
        }
        let span = usize::from(record.colspan);
        let end = column.checked_add(span).ok_or(Error::Span)?;
        if span == 0 {
            return Err(Error::Span);
        }
        occupied.resize(occupied.len().max(end), 0);
        if occupied[column..end].iter().any(|end| *end > row) {
            return Err(Error::Span);
        }
        occupied[column..end].fill(last);
        let range = index.element_range(record.element).ok_or(Error::Source)?;
        if range.start.scope != source.start.scope
            || range.start.block != source.start.block
            || range.start < source.start
            || range.end > source.end
        {
            return Err(Error::Source);
        }
        rows[row].cells.push(cells.len());
        cells.push(Cell {
            element: record.element,
            row,
            last,
            col: column,
            span,
            source: range,
        });
        column = end;
    }
    if cells.len() != measured.len() {
        return Err(Error::Geometry);
    }
    Ok((cells, occupied.len()))
}
