//! Revision-owned native table state shared with the temporary compatibility adapter.

mod prepare;
mod protocol;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::book_loader::ReflowBook;
use ebook_engine::metrics::units::{UnitContext, UnitExtent, UnitInput};
use protocol::Unit;
pub use protocol::{Metrics, Reply, Request, Resolved};

/// Rejected source, geometry, metric reply or interrupted ownership.
#[derive(Debug)]
pub enum Error {
    /// A violated measurement/source contract.
    Invalid(&'static str),
    /// Invalid native table occupancy.
    Grid(ebook_engine::linebreak::table_grid::Error),
    /// Invalid native cell lines.
    Cells(ebook_engine::linebreak::table_cells::Error),
    /// Invalid or non-progressing continuation.
    Cuts(ebook_engine::linebreak::table_cuts::Error),
    /// Metric message encoding failed.
    Encoding(serde_json::Error),
}
impl std::fmt::Display for Error {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Invalid(message) => out.write_str(message),
            Self::Grid(error) => error.fmt(out),
            Self::Cells(error) => error.fmt(out),
            Self::Cuts(error) => error.fmt(out),
            Self::Encoding(error) => error.fmt(out),
        }
    }
}
impl std::error::Error for Error {}
impl From<&'static str> for Error {
    fn from(value: &'static str) -> Self {
        Self::Invalid(value)
    }
}
impl From<ebook_engine::linebreak::table_grid::Error> for Error {
    fn from(value: ebook_engine::linebreak::table_grid::Error) -> Self {
        Self::Grid(value)
    }
}
impl From<ebook_engine::linebreak::table_cells::Error> for Error {
    fn from(value: ebook_engine::linebreak::table_cells::Error) -> Self {
        Self::Cells(value)
    }
}
impl From<ebook_engine::linebreak::table_cuts::Error> for Error {
    fn from(value: ebook_engine::linebreak::table_cuts::Error) -> Self {
        Self::Cuts(value)
    }
}
impl From<serde_json::Error> for Error {
    fn from(value: serde_json::Error) -> Self {
        Self::Encoding(value)
    }
}

#[derive(Default)]
struct UnitCache {
    contexts: HashMap<Arc<UnitContext>, usize>,
    by_context: HashMap<usize, HashMap<String, usize>>,
    inputs: Vec<UnitInput>,
    extents: Vec<Option<UnitExtent>>,
}
impl UnitCache {
    fn context(&mut self, value: &Arc<UnitContext>) -> usize {
        let next = self.contexts.len();
        *self.contexts.entry(Arc::clone(value)).or_insert(next)
    }

    fn intern(&mut self, context: usize, input: &UnitInput) -> usize {
        let known = self.by_context.entry(context).or_default();
        if let Some(&id) = known.get(&input.html) {
            return id;
        }
        let id = self.inputs.len();
        known.insert(input.html.clone(), id);
        self.inputs.push(input.clone());
        self.extents.push(None);
        id
    }
}

/// One native layout revision, or one owned whole-source compatibility operation.
#[derive(Default)]
pub struct Session {
    identity: Option<(u64, String)>,
    cache: UnitCache,
    pending: Option<prepare::Pending>,
    sequence: u64,
    outstanding: Vec<usize>,
    requested_cells: Vec<usize>,
}

impl Session {
    /// Release matching compatibility state, including its metric cache.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn cancel(&mut self, source: &str, revision: &str) {
        if self
            .identity
            .as_ref()
            .is_some_and(|(id, value)| id.to_string() == source && value == revision)
        {
            *self = Self::default();
        }
    }

    /// Consume primitives or the exact outstanding metrics for the captured book.
    ///
    /// # Errors
    /// Rejects mismatched ownership, invalid input, missing metrics or cancellation.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn answer(
        &mut self,
        book: Arc<ReflowBook>,
        revision: &str,
        request: Request,
        cancelled: impl Fn() -> bool,
    ) -> Result<Reply, Error> {
        if cancelled() {
            self.pending = None;
            return Err(Error::Invalid("Table layout cancelled"));
        }
        match request {
            Request::Cancel => {
                self.cancel(&book.source_id.to_string(), revision);
                return Ok(Reply::Complete { tables: Vec::new() });
            }
            Request::Prepare {
                theme,
                width,
                tables,
            } => {
                let identity = (book.source_id, revision.to_owned());
                if self.identity.as_ref() != Some(&identity) {
                    *self = Self::default();
                    self.identity = Some(identity);
                }
                if self.pending.is_some() {
                    return Err(Error::Invalid("Overlapping table preparation"));
                }
                self.pending = Some(prepare::start(
                    book,
                    &theme,
                    width,
                    tables,
                    &mut self.cache,
                    &cancelled,
                )?);
            }
            Request::Metrics { reply } => self.accept(&book, revision, reply)?,
        }
        self.next(&cancelled)
    }

    fn accept(
        &mut self,
        book: &Arc<ReflowBook>,
        revision: &str,
        reply: Metrics,
    ) -> Result<(), Error> {
        let pending = self
            .pending
            .as_mut()
            .ok_or("Unexpected table metric reply")?;
        if !Arc::ptr_eq(&pending.book, book)
            || self
                .identity
                .as_ref()
                .is_none_or(|(id, value)| *id != book.source_id || value != revision)
            || reply.sequence != self.sequence.to_string()
            || reply.extents.len() != self.outstanding.len()
            || reply.cells.len() != self.requested_cells.len()
            || reply.extents.iter().any(|v| !valid(*v))
            || reply
                .cells
                .iter()
                .zip(&self.requested_cells)
                .any(|(cell, id)| {
                    cell.element != *id
                        || !valid(cell.strut)
                        || cell.strut.ascent + cell.strut.descent <= 0.0
                        || cell.objects.iter().any(|object| !valid(object.extent))
                })
        {
            return Err(Error::Invalid("Invalid table metric reply"));
        }
        for (id, extent) in self.outstanding.drain(..).zip(reply.extents) {
            self.cache.extents[id] = Some(extent);
        }
        for cell in reply.cells {
            pending.cell_metrics.insert(cell.element, cell);
        }
        self.requested_cells.clear();
        Ok(())
    }

    fn next(&mut self, cancelled: &impl Fn() -> bool) -> Result<Reply, Error> {
        let pending = self.pending.as_ref().ok_or("Missing table preparation")?;
        let mut inputs = Vec::new();
        let mut bytes = 128_usize;
        let mut selected = HashSet::new();
        for table in &pending.tables {
            for cell in &table.cells {
                if cancelled() {
                    return Err(Error::Invalid("Table layout cancelled"));
                }
                if !pending.cell_metrics.contains_key(&cell.element) {
                    let cost = cell.element.to_string().len() + 1;
                    if self.requested_cells.len() >= 128 || bytes.saturating_add(cost) > 65536 {
                        continue;
                    }
                    bytes += cost;
                    self.requested_cells.push(cell.element);
                }
                for &id in cell.measurements.iter().flatten() {
                    if self.cache.extents[id].is_some() || selected.contains(&id) {
                        continue;
                    }
                    let unit = Unit {
                        cell: cell.element,
                        html: self.cache.inputs[id].html.clone(),
                    };
                    let cost = serde_json::to_vec(&unit)?.len() + 1;
                    if !inputs.is_empty() && bytes.saturating_add(cost) > 65536 {
                        continue;
                    }
                    bytes = bytes.saturating_add(cost);
                    selected.insert(id);
                    self.outstanding.push(id);
                    inputs.push(unit);
                }
            }
        }
        if !inputs.is_empty() || !self.requested_cells.is_empty() {
            self.sequence = self
                .sequence
                .checked_add(1)
                .ok_or("Table measurement sequence exhausted")?;
            return Ok(Reply::Metrics {
                sequence: self.sequence.to_string(),
                inputs,
                cells: self.requested_cells.clone(),
            });
        }
        let pending = self
            .pending
            .take()
            .ok_or("Missing completed table preparation")?;
        prepare::finish(pending, &self.cache, cancelled)
    }
}

fn valid(value: UnitExtent) -> bool {
    [value.advance, value.ascent, value.descent]
        .iter()
        .all(|v| v.is_finite() && *v >= 0.0)
}
