//! Encounter-local unit preparation restricted to oversized source row groups.

use super::protocol::{CellMetrics, Table, Theme};
use super::{Error, Reply, Resolved, UnitCache};
use crate::book_loader::ReflowBook;
use ebook_engine::html::units::UnitEmitter;
use ebook_engine::linebreak::cursor::text::{Entry, Layout};
use ebook_engine::linebreak::{table_cells::CellLines, table_cuts, table_grid, TableGeometry};
use ebook_engine::metrics::units::{UnitExtent, UnitInput};
use ebook_engine::source::text::units::{units, UnitKind};
use ebook_engine::style::reader::{ReaderStyle, BASE_CSS, FOOT_CSS};
use std::collections::HashMap;
use std::sync::Arc;

pub(super) struct PendingCell {
    pub element: usize,
    entries: Vec<Entry>,
    pub measurements: Vec<Option<usize>>,
    width: f32,
    indent: f32,
    align: ebook_engine::style::TextAlign,
    decoration: [f32; 2],
}

pub(super) struct PendingTable {
    grid: table_grid::Grid,
    raw: Table,
    pub cells: Vec<PendingCell>,
}

pub(super) struct Pending {
    pub book: Arc<ReflowBook>,
    pub tables: Vec<PendingTable>,
    pub cell_metrics: HashMap<usize, CellMetrics>,
}

pub(super) fn start(
    book: Arc<ReflowBook>,
    theme: &Theme,
    width: f32,
    tables: Vec<Table>,
    cache: &mut UnitCache,
    cancelled: &impl Fn() -> bool,
) -> Result<Pending, Error> {
    if [
        width,
        theme.font_size,
        theme.line_height,
        theme.note_line_height,
        theme.heading_scale,
        theme.note_scale,
        theme.verse_scale,
        theme.root_size,
    ]
    .iter()
    .any(|v| !v.is_finite() || *v <= 0.0)
    {
        return Err("Invalid table typography".into());
    }
    let index = &book.source.index;
    let mut prepared = Vec::with_capacity(tables.len());
    let mut split_groups = Vec::with_capacity(tables.len());
    for raw in tables {
        if cancelled() {
            return Err("Table preparation cancelled".into());
        }
        let mut edges = Vec::with_capacity(raw.cells.len());
        edges.extend(raw.cells.iter().map(|cell| cell.edges.clone()));
        let grid = table_grid::Grid::new(index, raw.element, &edges)?;
        if !raw.width.is_finite()
            || raw.width < 0.0
            || !raw.height.is_finite()
            || raw.height < 0.0
            || raw.rows.len() != grid.rows.len()
            || raw
                .rows
                .iter()
                .any(|(top, height)| top + height > raw.height + 1.0)
        {
            return Err("Invalid table border dimensions".into());
        }
        split_groups.push(table_cuts::oversized(&grid, &raw.rows, &raw.boxes)?);
        prepared.push(PendingTable {
            grid,
            raw,
            cells: Vec::new(),
        });
    }
    if split_groups.iter().any(|groups| !groups.is_empty()) {
        let description = ReaderStyle {
            font_size: theme.font_size,
            line_height: theme.line_height,
            note_line_height: theme.note_line_height,
            heading_scale: theme.heading_scale,
            note_scale: theme.note_scale,
            verse_scale: theme.verse_scale,
            root_size: theme.root_size,
        };
        let css = description.theme_css(&theme.heading, &theme.verse, &theme.note);
        let sheets = [BASE_CSS, css.as_str(), FOOT_CSS, book.book_css.as_str()];
        let mut emitter = UnitEmitter::new(
            &book.source,
            &sheets,
            description.root(),
            &theme.body,
            width,
        );
        for (table, groups) in prepared.iter_mut().zip(split_groups) {
            if groups.is_empty() {
                continue;
            }
            prepare_cells(&book, table, &groups, &mut emitter, cache, cancelled)?;
        }
    }
    Ok(Pending {
        book,
        tables: prepared,
        cell_metrics: HashMap::new(),
    })
}

fn prepare_cells(
    book: &ReflowBook,
    table: &mut PendingTable,
    groups: &[table_grid::Group],
    emitter: &mut UnitEmitter<'_, '_>,
    cache: &mut UnitCache,
    cancelled: &impl Fn() -> bool,
) -> Result<(), Error> {
    let index = &book.source.index;
    let block = index
        .block_index(table.grid.source.start.scope, table.grid.source.start.block)
        .ok_or("Missing table block")?;
    let atoms = index.atoms(block).ok_or("Missing table atoms")?;
    let mut source_units = units(index, block)
        .ok_or("Missing table units")?
        .into_iter()
        .peekable();
    table.raw.boxes.row_minimum = vec![0.0; table.grid.rows.len()];
    for group in groups {
        for row in &table.grid.rows[group.first..group.end] {
            let position = table
                .grid
                .rows
                .binary_search_by_key(&row.element, |row| row.element)
                .map_err(|_| Error::Invalid("Missing table row"))?;
            table.raw.boxes.row_minimum[position] = emitter
                .box_style(row.element, false)?
                .height
                .unwrap_or(0.0)
                .max(0.0);
        }
    }
    for (raw, placement) in table.raw.cells.iter().zip(&table.grid.cells) {
        if cancelled() {
            return Err("Table preparation cancelled".into());
        }
        if !groups
            .iter()
            .any(|group| placement.row >= group.first && placement.row < group.end)
        {
            continue;
        }
        while source_units
            .peek()
            .is_some_and(|unit| unit.source.start < placement.source.start)
        {
            source_units.next();
        }
        let (entries, measurements) = cell_entries(
            index,
            atoms,
            &mut source_units,
            placement.source.end,
            emitter,
            cache,
            cancelled,
        )?;
        let align = match raw.align.as_str() {
            "left" => ebook_engine::style::TextAlign::Left,
            "right" => ebook_engine::style::TextAlign::Right,
            "center" => ebook_engine::style::TextAlign::Center,
            "justify" => ebook_engine::style::TextAlign::Justify,
            "end" => ebook_engine::style::TextAlign::End,
            _ => ebook_engine::style::TextAlign::Start,
        };
        let minimum = emitter
            .box_style(raw.edges.element, false)?
            .height
            .unwrap_or(0.0)
            .max(0.0);
        table.cells.push(PendingCell {
            element: raw.edges.element,
            entries,
            measurements,
            width: raw.width,
            indent: raw.indent,
            align,
            decoration: [raw.frame, minimum],
        });
    }
    Ok(())
}

pub(super) fn finish(
    mut pending: Pending,
    cache: &UnitCache,
    cancelled: &impl Fn() -> bool,
) -> Result<Reply, Error> {
    let index = &pending.book.source.index;
    let mut resolved = Vec::with_capacity(pending.tables.len());
    for table in pending.tables {
        if cancelled() {
            return Err("Table preparation cancelled".into());
        }
        let mut cells = Vec::with_capacity(table.cells.len());
        for mut cell in table.cells {
            let metrics = pending
                .cell_metrics
                .remove(&cell.element)
                .ok_or("Missing table cell metrics")?;
            let mut extents = Vec::with_capacity(cell.entries.len());
            for measurement in cell.measurements {
                extents.push(match measurement {
                    Some(id) => cache
                        .extents
                        .get(id)
                        .and_then(|v| *v)
                        .ok_or("Missing table unit metric")?,
                    None => UnitExtent {
                        advance: 0.0,
                        ascent: 0.0,
                        descent: 0.0,
                    },
                });
            }
            bind_objects(index, &mut cell.entries, &metrics)?;
            let layout = Layout {
                width: cell.width,
                indent: cell.indent,
                strut: metrics.strut,
                before: 0.0,
                after: 0.0,
                align: cell.align,
            };
            cells.push(CellLines::layout(
                index,
                cell.element,
                cell.entries,
                layout,
                cell.decoration,
                &extents,
                cancelled,
            )?);
        }
        let parts = table_cuts::choose(
            index,
            &table.grid,
            &table.raw.rows,
            &cells,
            &table.raw.boxes,
            cancelled,
        )?;
        let geometry = TableGeometry {
            block: table.grid.source.start.block,
            atom: table.grid.source.start.atom,
            end: table.grid.source.end.atom,
            width: table.raw.width,
            height: table.raw.height,
            margin_top: table.raw.boxes.margin_top,
            margin_bottom: table.raw.boxes.margin_bottom,
            rows: table.raw.rows,
            columns: table.grid.columns.clone(),
            frame: table.raw.boxes.frame,
            parts,
        };
        if !geometry.is_valid() {
            return Err("Invalid native table geometry".into());
        }
        resolved.push(Resolved {
            grid: table.grid,
            geometry,
        });
    }
    Ok(Reply::Complete { tables: resolved })
}

type Entries = (Vec<Entry>, Vec<Option<usize>>);

fn cell_entries(
    index: &ebook_engine::source::SourceIndex,
    atoms: &[ebook_engine::source::Atom],
    source_units: &mut std::iter::Peekable<
        std::vec::IntoIter<ebook_engine::source::text::units::TextUnit>,
    >,
    end: ebook_engine::source::Address,
    emitter: &mut UnitEmitter<'_, '_>,
    cache: &mut UnitCache,
    cancelled: &impl Fn() -> bool,
) -> Result<Entries, Error> {
    let mut entries = Vec::new();
    let mut measurements = Vec::new();
    let mut context = None;
    let mut plain = HashMap::<UnitKind, HashMap<String, UnitInput>>::new();
    while source_units
        .peek()
        .is_some_and(|unit| unit.source.start < end)
    {
        if cancelled() {
            return Err("Table preparation cancelled".into());
        }
        let unit = source_units.next().ok_or("Missing table unit")?;
        let run = index.runs.get(
            index
                .runs
                .partition_point(|run| run.text.end <= unit.text.start),
        );
        let stop = unit.source.end.atom as usize + usize::from(unit.source.end.byte > 0);
        let direct = matches!(
            unit.kind,
            UnitKind::Text | UnitKind::Space | UnitKind::Sticky | UnitKind::Preserved
        ) && run.is_some_and(|run| {
            let same_parent = run.parent == unit.element;
            same_parent && run.text.start <= unit.text.start && run.text.end >= unit.text.end
        }) && atoms
            .get(unit.source.start.atom as usize..stop)
            .is_some_and(|atoms| {
                atoms.iter().all(|atom| {
                    matches!(
                        atom.kind,
                        ebook_engine::source::AtomKind::Text
                            | ebook_engine::source::AtomKind::Collapsible
                            | ebook_engine::source::AtomKind::Sticky
                            | ebook_engine::source::AtomKind::Preserved
                    )
                })
            });
        let text = &index.text[unit.text.clone()];
        let input = if direct {
            let known = plain.entry(unit.kind).or_default();
            if let Some(input) = known.get(text) {
                Some(input.clone())
            } else {
                let input = emitter.emit(&unit)?.ok_or("Missing plain table unit")?;
                known.insert(text.to_owned(), input.clone());
                Some(input)
            }
        } else {
            emitter.emit(&unit)?
        };
        measurements.push(input.as_ref().map(|input| {
            let context = *context.get_or_insert_with(|| cache.context(&input.context));
            cache.intern(context, input)
        }));
        entries.push(Entry {
            unit,
            input,
            object: None,
            note: None,
        });
    }
    Ok((entries, measurements))
}

fn bind_objects(
    index: &ebook_engine::source::SourceIndex,
    entries: &mut [Entry],
    metrics: &CellMetrics,
) -> Result<(), Error> {
    let mut object_count = 0;
    for entry in entries {
        if entry.unit.kind != UnitKind::Object {
            continue;
        }
        let block = index
            .block_index(entry.unit.source.start.scope, entry.unit.source.start.block)
            .ok_or("Missing cell source")?;
        let empty = index
            .atoms(block)
            .and_then(|atoms| atoms.get(entry.unit.source.start.atom as usize))
            .is_some_and(|atom| {
                atom.kind == ebook_engine::source::AtomKind::Terminal && atom.text.is_empty()
            });
        entry.object = Some(if empty {
            UnitExtent {
                advance: 0.0,
                ascent: 0.0,
                descent: 0.0,
            }
        } else {
            object_count += 1;
            metrics
                .objects
                .iter()
                .find(|object| index.element_range(object.element) == Some(entry.unit.source))
                .ok_or("Missing table object extent")?
                .extent
        });
    }
    if object_count != metrics.objects.len() {
        return Err("Unexpected table object extent".into());
    }
    Ok(())
}
