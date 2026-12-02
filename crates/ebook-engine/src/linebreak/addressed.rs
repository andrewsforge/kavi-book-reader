//! Appending finalized addressed content to a flow for the single allocator.
//!
//! Complete-unit lines, measured block objects, terminals and table parts become
//! the same flow lines the resumable page cursor already consumes; retained note
//! layouts supply footers. No second allocator or line selector is involved.

use super::line::Line;
use super::notes::NoteLayout;
use super::{Flow, FlowLine, TableGeometry};
use crate::source::Scope;

fn height_of(height: f32) -> Result<f32, &'static str> {
    if height.is_finite() && height >= 0.0 {
        Ok(height)
    } else {
        Err("Invalid flow line height")
    }
}

impl Flow {
    fn leaf(&mut self, block: u32, atom: u32, height: f32) -> Result<usize, &'static str> {
        self.lines.push(FlowLine {
            height: height_of(height)?,
            block,
            atom,
            flags: 0,
        });
        self.blocks = self.blocks.max(block.saturating_add(1));
        Ok(self.lines.len() - 1)
    }

    /// Append one finalized body line with its box costs and note references.
    ///
    /// # Errors
    /// Rejects a note line, a start inside an atom and an invalid height.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn push_line(&mut self, line: &Line) -> Result<(), &'static str> {
        let start = line.source.start;
        if start.scope != Scope::Body || start.byte != 0 {
            return Err("Flow lines start at a body atom boundary");
        }
        let index = self.leaf(
            start.block,
            start.atom,
            line.before + line.height + line.after,
        )?;
        let owner = u32::try_from(index).map_err(|_| "Flow exceeds u32 lines")?;
        self.notes_at
            .extend(line.notes.iter().map(|reference| (owner, reference.note)));
        Ok(())
    }

    /// Append a block image or cover at its first atom by its measured occupied height.
    ///
    /// # Errors
    /// Rejects an invalid height.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn push_object(&mut self, block: u32, atom: u32, height: f32) -> Result<(), &'static str> {
        let line = self.leaf(block, atom, height)?;
        self.objects.insert(line);
        Ok(())
    }

    /// Append a fixed-height terminal at its first atom.
    ///
    /// # Errors
    /// Rejects an invalid height.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn push_leaf(&mut self, block: u32, atom: u32, height: f32) -> Result<(), &'static str> {
        self.leaf(block, atom, height).map(|_| ())
    }

    /// Append a measured table's legal parts and their note references.
    ///
    /// # Errors
    /// Rejects invalid geometry.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn push_table(
        &mut self,
        table: &TableGeometry,
        note: impl Fn(&str) -> Option<u32>,
    ) -> Result<(), &'static str> {
        if !table.is_valid() {
            return Err("Invalid table geometry");
        }
        super::tables::append(self, table.block, table, note);
        self.blocks = self.blocks.max(table.block.saturating_add(1));
        Ok(())
    }

    /// Retain one note's addressed layout for footer allocation.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn retain_note(&mut self, layout: NoteLayout) {
        let note = layout.note() as usize;
        if self.note_layouts.len() <= note {
            self.note_layouts.resize(note + 1, None);
        }
        self.note_layouts[note] = Some(layout);
    }
}
