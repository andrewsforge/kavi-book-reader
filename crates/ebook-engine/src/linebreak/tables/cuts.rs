//! Native row-group placement and demand-driven cuts inside oversized groups.

use super::cells::CellLines;
use super::grid::{Cell, Grid, Group};
use super::TablePart;
use crate::source::{Address, SourceIndex};

/// Ancestor costs retained around a rendered table fragment.
#[derive(Clone, Copy, Debug, serde::Deserialize)]
pub struct Ancestor {
    /// Inclusive and exclusive source atom boundaries.
    pub first: u32,
    pub end: u32,
    /// Whether continued source slices suppress the corresponding outer margin.
    pub split: bool,
    /// Computed vertical margins and padding/border frame.
    pub top: f32,
    pub bottom: f32,
    pub frame: f32,
}

/// Measured page constraints and the table's per-fragment decoration.
#[derive(Clone, Debug, serde::Deserialize)]
pub struct BoxMetrics {
    /// Available page height in CSS pixels.
    pub available: f32,
    /// Table border/spacing outside the measured row bands.
    pub frame: f32,
    /// Measured empty table border-box minimum, retaining declared table height.
    pub table_minimum: f32,
    /// Computed outer margins.
    pub margin_top: f32,
    pub margin_bottom: f32,
    /// Declared row heights resolved natively only for internally split groups.
    #[serde(skip)]
    pub row_minimum: Vec<f32>,
    /// Ancestor costs outside the table itself.
    pub ancestors: Vec<Ancestor>,
}

/// Invalid geometry, an indivisible oversized line, or cancelled ownership.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Source or geometry input is incomplete or non-finite.
    Input,
    /// One native line and its decoration cannot fit a fresh page.
    Capacity,
    /// A cut lies inside an indivisible source atom.
    Boundary,
    /// The owning layout was cancelled.
    Cancelled,
}

impl std::fmt::Display for Error {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str(match self {
            Self::Input => "Invalid native table fragment input",
            Self::Capacity => "Table cell content cannot fit a fresh column",
            Self::Boundary => "Table continuation crosses an indivisible source atom",
            Self::Cancelled => "Table continuation cancelled",
        })
    }
}
impl std::error::Error for Error {}

impl BoxMetrics {
    fn content_height(&self, height: f32, repeat: f32) -> f32 {
        height.max((self.table_minimum - self.frame - repeat).max(0.0))
    }

    fn fits(&self, start: u32, end: u32, height: f32, repeat: f32) -> bool {
        let ancestors = self
            .ancestors
            .iter()
            .map(|a| {
                a.frame
                    + if !a.split || start <= a.first {
                        a.top
                    } else {
                        0.0
                    }
                    + if !a.split || end >= a.end {
                        a.bottom
                    } else {
                        0.0
                    }
            })
            .sum::<f32>();
        (height + repeat + self.frame).max(self.table_minimum)
            + self.margin_top
            + self.margin_bottom
            + ancestors
            <= self.available
    }
}

fn bands(grid: &Grid, rows: &[(f32, f32)], boxes: &BoxMetrics) -> Result<Vec<f32>, Error> {
    if rows.len() != grid.rows.len()
        || grid.header_rows > rows.len()
        || grid
            .groups
            .iter()
            .any(|group| group.first >= group.end || group.end > rows.len())
        || !boxes.available.is_finite()
        || boxes.available <= 0.0
        || [boxes.frame, boxes.margin_top, boxes.margin_bottom]
            .iter()
            .any(|v| !v.is_finite())
        || boxes.frame < 0.0
        || !boxes.table_minimum.is_finite()
        || boxes.table_minimum < 0.0
        || boxes.ancestors.iter().any(|a| {
            a.first > a.end
                || [a.top, a.bottom, a.frame].iter().any(|v| !v.is_finite())
                || a.frame < 0.0
        })
        || rows.iter().any(|(top, height)| {
            !top.is_finite() || *top < 0.0 || !height.is_finite() || *height < 0.0
        })
        || rows.windows(2).any(|pair| pair[0].0 > pair[1].0)
    {
        return Err(Error::Input);
    }
    let mut sums = Vec::with_capacity(rows.len() + 1);
    sums.push(0.0);
    let mut sum = 0_f32;
    for &(_, height) in rows {
        sum += height;
        sums.push(sum);
    }
    if !sum.is_finite() {
        return Err(Error::Input);
    }
    Ok(sums)
}

/// Select exactly those groups that require internal cell lines.
///
/// Complete groups retain browser-measured row heights, including admitted CSS
/// height and rowspan distribution; selecting a group is a native decision.
///
/// # Errors
/// Rejects inconsistent or non-finite measured row geometry.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn oversized(
    grid: &Grid,
    rows: &[(f32, f32)],
    boxes: &BoxMetrics,
) -> Result<Vec<Group>, Error> {
    let sums = bands(grid, rows, boxes)?;
    Ok(grid
        .groups
        .iter()
        .copied()
        .filter(|group| {
            !boxes.fits(
                grid.rows[group.first].first,
                grid.rows[group.end - 1].end,
                sums[group.end] - sums[group.first],
                0.0,
            )
        })
        .collect())
}

fn boundary(index: &SourceIndex, address: Address) -> Result<u32, Error> {
    if address.byte == 0 {
        return Ok(address.atom);
    }
    let block = index
        .block_index(address.scope, address.block)
        .ok_or(Error::Boundary)?;
    let atom = index
        .atoms(block)
        .and_then(|atoms| atoms.get(address.atom as usize))
        .ok_or(Error::Boundary)?;
    let length = if atom.text.is_empty() {
        1
    } else {
        atom.text.len()
    };
    if address.byte != length {
        return Err(Error::Boundary);
    }
    address.atom.checked_add(1).ok_or(Error::Boundary)
}

struct GroupLines<'a> {
    grid: &'a Grid,
    group: Group,
    cells: Vec<(&'a Cell, &'a CellLines)>,
    boxes: &'a BoxMetrics,
}

impl GroupLines<'_> {
    fn height(&self, start: u32, end: u32) -> Result<f32, Error> {
        let first = self
            .grid
            .rows
            .partition_point(|row| row.end <= start)
            .max(self.group.first);
        let last = self
            .grid
            .rows
            .partition_point(|row| row.first < end)
            .min(self.group.end);
        if first >= last {
            return Ok(0.0);
        }
        let address = |atom| Address {
            atom,
            byte: 0,
            ..self.grid.source.start
        };
        let mut tops = vec![0_f32; last - first + 1];
        let mut constraints = vec![Vec::new(); last - first];
        for &(placement, cell) in &self.cells {
            if placement.row >= last || placement.last <= first {
                continue;
            }
            let begin = placement.row.max(first) - first;
            let finish = placement.last.min(last) - first - 1;
            constraints[finish].push((begin, cell.fragment_height(address(start), address(end))));
        }
        for row in first..last {
            let at = row - first;
            let minimum = self.boxes.row_minimum.get(row).copied().unwrap_or(0.0);
            tops[at + 1] = tops[at + 1].max(tops[at] + minimum);
            for &(begin, height) in &constraints[at] {
                tops[at + 1] = tops[at + 1].max(tops[begin] + height);
            }
        }
        tops[last - first]
            .is_finite()
            .then_some(tops[last - first])
            .ok_or(Error::Input)
    }

    fn split(
        &self,
        index: &SourceIndex,
        header_end: u32,
        header: f32,
        cancelled: &impl Fn() -> bool,
    ) -> Result<Vec<TablePart>, Error> {
        let mut start = self.grid.rows[self.group.first].first;
        let end = self.grid.rows[self.group.end - 1].end;
        let mut stops = Vec::new();
        for &(_, cell) in &self.cells {
            if cancelled() {
                return Err(Error::Cancelled);
            }
            for line in &cell.lines {
                let cut = boundary(index, line.source.end)?;
                if cut > start && cut < end {
                    stops.push(cut);
                }
            }
        }
        stops.push(end);
        stops.sort_unstable();
        stops.dedup();
        let mut parts = Vec::new();
        while start < end {
            if cancelled() {
                return Err(Error::Cancelled);
            }
            let at = stops.partition_point(|cut| *cut <= start);
            let minimum = *stops.get(at).ok_or(Error::Input)?;
            let minimum_height = self.height(start, minimum)?;
            let repeat =
                if start >= header_end && self.boxes.fits(start, minimum, minimum_height, header) {
                    header
                } else {
                    0.0
                };
            if !self.boxes.fits(start, minimum, minimum_height, repeat) {
                return Err(Error::Capacity);
            }
            let (mut low, mut high) = (at, stops.len());
            while low + 1 < high {
                if cancelled() {
                    return Err(Error::Cancelled);
                }
                let middle = low + (high - low) / 2;
                if self.boxes.fits(
                    start,
                    stops[middle],
                    self.height(start, stops[middle])?,
                    repeat,
                ) {
                    low = middle;
                } else {
                    high = middle;
                }
            }
            let stop = stops[low];
            parts.push(TablePart {
                start,
                end: stop,
                height: self.boxes.content_height(self.height(start, stop)?, repeat),
                repeat,
                notes: Vec::new(),
            });
            start = stop;
        }
        Ok(parts)
    }
}

/// Place measured whole groups and split only the groups owning supplied lines.
///
/// Header copies charge geometry only. Original note references are bound once
/// to the final disjoint source ranges, independently of repeated presentation.
///
/// # Errors
/// Rejects missing required cell lines, invalid source coverage or capacity.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn choose(
    index: &SourceIndex,
    grid: &Grid,
    rows: &[(f32, f32)],
    cells: &[CellLines],
    boxes: &BoxMetrics,
    cancelled: impl Fn() -> bool,
) -> Result<Vec<TablePart>, Error> {
    let sums = bands(grid, rows, boxes)?;
    if boxes.row_minimum.iter().any(|v| !v.is_finite() || *v < 0.0) {
        return Err(Error::Input);
    }
    let first = grid.source.start.atom;
    let end = grid.source.end.atom;
    let header_end = grid
        .header_rows
        .checked_sub(1)
        .map_or(first, |row| grid.rows[row].end);
    let header_height = sums[grid.header_rows];
    let header = if grid.header_rows > 0 && boxes.fits(first, header_end, header_height, 0.0) {
        header_height
    } else {
        0.0
    };
    let mut parts = Vec::with_capacity(grid.groups.len());
    if grid.rows.is_empty() {
        if first >= end || !boxes.fits(first, end, 0.0, 0.0) {
            return Err(Error::Capacity);
        }
        parts.push(TablePart {
            start: first,
            end,
            height: boxes.content_height(0.0, 0.0),
            repeat: 0.0,
            notes: Vec::new(),
        });
    }
    for &group in &grid.groups {
        if cancelled() {
            return Err(Error::Cancelled);
        }
        let start = grid.rows[group.first].first;
        let stop = grid.rows[group.end - 1].end;
        let height = sums[group.end] - sums[group.first];
        if boxes.fits(start, stop, height, 0.0) {
            let repeat = if start >= header_end && boxes.fits(start, stop, height, header) {
                header
            } else {
                0.0
            };
            parts.push(TablePart {
                start,
                end: stop,
                height: boxes.content_height(height, repeat),
                repeat,
                notes: Vec::new(),
            });
        } else {
            let mut group_cells = Vec::new();
            for row in &grid.rows[group.first..group.end] {
                for &position in &row.cells {
                    let placement = &grid.cells[position];
                    let cell = cells
                        .binary_search_by_key(&placement.element, |cell| cell.element)
                        .ok()
                        .and_then(|position| cells.get(position))
                        .ok_or(Error::Input)?;
                    if cell.source != placement.source {
                        return Err(Error::Input);
                    }
                    group_cells.push((placement, cell));
                }
            }
            let lines = GroupLines {
                grid,
                group,
                cells: group_cells,
                boxes,
            };
            parts.extend(lines.split(index, header_end, header, &cancelled)?);
        }
    }
    if parts.first().is_none_or(|p| p.start != first)
        || parts.last().is_none_or(|p| p.end != end)
        || parts.windows(2).any(|pair| pair[0].end != pair[1].start)
    {
        return Err(Error::Input);
    }
    bind_notes(index, grid, &mut parts, &cancelled)?;
    #[cfg(all(debug_assertions, feature = "trace_logs"))]
    tracing::trace!(
        element = grid.element,
        parts = parts.len(),
        header_rows = grid.header_rows,
        "Native table continuations selected"
    );
    Ok(parts)
}

fn bind_notes(
    index: &SourceIndex,
    grid: &Grid,
    parts: &mut [TablePart],
    cancelled: &impl Fn() -> bool,
) -> Result<(), Error> {
    let begin = index
        .links
        .partition_point(|link| link.element < grid.element);
    for link in &index.links[begin..] {
        if cancelled() {
            return Err(Error::Cancelled);
        }
        let range = index.element_range(link.element).ok_or(Error::Input)?;
        if range.start >= grid.source.end {
            break;
        }
        if link.kind != crate::dom::LinkKind::Note || range.start < grid.source.start {
            continue;
        }
        let position = parts.partition_point(|part| part.end <= range.start.atom);
        let part = parts.get_mut(position).ok_or(Error::Input)?;
        let id = link.href.trim_start_matches('#');
        if !part.notes.iter().any(|value| value == id) {
            part.notes.push(id.to_owned());
        }
    }
    Ok(())
}
