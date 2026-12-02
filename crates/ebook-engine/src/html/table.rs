//! Ready table parts: semantic cells at fixed columns, cut at Rust-selected ranges.
//!
//! The browser wraps the selected cell content. Rust selects rows and cell
//! source ranges, repeated-header decoration and the expected height, carried
//! as `data-kavi-table-height` for validation before the page is published.

use super::page::{Kind, Piece, TablePart};
use super::subtree::{Shell, Writer};
use std::fmt::Write as _;

/// Write the selected part of one measured table inside its block ancestors.
///
/// Ancestors between the block root and the table keep their original markup;
/// at a table seam they lose the margin on the continued side, as before.
pub fn write(
    writer: &Writer<'_>,
    root: usize,
    part: &TablePart<'_>,
    out: &mut String,
    pieces: &mut Vec<Piece>,
) -> Result<(), &'static str> {
    let index = writer.index;
    let grid = part.grid;
    let geometry = part.geometry;
    if !(geometry.atom..part.end).contains(&part.start) || part.end > geometry.end {
        return Err("Table part outside its table");
    }
    let path = writer.path(root, grid.element)?;
    for &node in &path {
        let range = index.element_range(node).ok_or("Missing table ancestor")?;
        let mut style = String::new();
        if part.start > range.start.atom {
            style.push_str("margin-top:0!important;");
        }
        if part.end < range.end.atom {
            style.push_str("margin-bottom:0!important;");
        }
        writer.open(node, Shell::style(&style), out);
    }
    let expected = geometry.frame
        + geometry
            .parts
            .iter()
            .find(|candidate| candidate.start == part.start)
            .filter(|_| part.repeat)
            .map_or(0.0, |candidate| candidate.repeat)
        + geometry
            .parts
            .iter()
            .filter(|candidate| candidate.start >= part.start && candidate.end <= part.end)
            .map(|candidate| candidate.height)
            .sum::<f32>();
    let mut attrs = String::new();
    write!(attrs, " data-kavi-table-height=\"{expected}\"")
        .map_err(|_| "Table formatting failed")?;
    let style = format!(
        "width:{}px!important;table-layout:fixed!important;",
        geometry.width
    );
    writer.open(
        grid.element,
        Shell {
            ids: true,
            style: &style,
            attrs: &attrs,
            rowspan: None,
        },
        out,
    );
    out.push_str("<colgroup>");
    for width in &geometry.columns {
        write!(out, "<col style=\"width:{width}px\">").map_err(|_| "Table formatting failed")?;
    }
    out.push_str("</colgroup>");
    let header_end = grid
        .header_rows
        .checked_sub(1)
        .and_then(|row| grid.rows.get(row))
        .map_or(geometry.atom, |row| row.end);
    if part.repeat && part.start >= header_end && grid.header_rows > 0 {
        let first = pieces.len();
        rows(
            writer,
            part,
            0,
            grid.header_rows,
            (geometry.atom, header_end),
            true,
            out,
            pieces,
        )?;
        for piece in &mut pieces[first..] {
            piece.kind = Kind::Decoration;
        }
    }
    if let Some(first) = grid.rows.iter().position(|row| row.end > part.start) {
        let last = first
            + grid.rows[first..]
                .iter()
                .take_while(|row| row.first < part.end)
                .count();
        rows(
            writer,
            part,
            first,
            last,
            (part.start, part.end),
            false,
            out,
            pieces,
        )?;
    }
    writer.close(grid.element, out);
    for &node in path.iter().rev() {
        writer.close(node, out);
    }
    Ok(())
}

/// Rows `[first, last)` with cells clipped to atoms `[from, to)`. The first row
/// also carries cells spanning into it, preceded by empty gaps for missing columns.
#[allow(
    clippy::too_many_arguments,
    reason = "one row band of the existing slice: its rows, clip and decoration flag"
)]
fn rows(
    writer: &Writer<'_>,
    part: &TablePart<'_>,
    first: usize,
    last: usize,
    (from, to): (u32, u32),
    repeated: bool,
    out: &mut String,
    pieces: &mut Vec<Piece>,
) -> Result<(), &'static str> {
    let grid = part.grid;
    out.push_str(if repeated {
        "<tbody data-kavi-table-repeat=\"true\" aria-hidden=\"true\">"
    } else {
        "<tbody>"
    });
    for row_index in first..last {
        let row = grid.rows.get(row_index).ok_or("Unknown table row")?;
        writer.open(row.element, Shell::ids(!repeated), out);
        let mut cells: Vec<usize> = row.cells.clone();
        if row_index == first {
            cells.extend(
                grid.cells
                    .iter()
                    .enumerate()
                    .filter(|(_, cell)| cell.row < first && cell.last > first)
                    .map(|(position, _)| position),
            );
        }
        cells.sort_by_key(|&position| grid.cells[position].col);
        let mut column = 0;
        for position in cells {
            let cell = grid.cells.get(position).ok_or("Unknown table cell")?;
            if row_index == first && cell.col > column {
                write!(
                    out,
                    "<td colspan=\"{}\" style=\"border:0;padding:0;\" aria-hidden=\"true\"></td>",
                    cell.col - column
                )
                .map_err(|_| "Table formatting failed")?;
            }
            let span = last.min(cell.last) - first.max(cell.row);
            writer.subtree_with(
                cell.element,
                Some((from, to)),
                Shell {
                    ids: !repeated,
                    style: "",
                    attrs: "",
                    rowspan: Some(span),
                },
                out,
                pieces,
            )?;
            column = cell.col + cell.span;
        }
        writer.close(row.element, out);
    }
    out.push_str("</tbody>");
    Ok(())
}
