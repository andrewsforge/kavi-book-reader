//! Table-fragment entry costs and note ownership in the shared line flow.

use super::super::{Ctx, FlowLine};

/// Page-local table decoration, charged once for each visible table fragment.
#[derive(Clone, Copy, Debug)]
pub struct TableLine {
    pub(crate) table: (u32, u32),
    pub(crate) frame: f32,
    pub(crate) repeat: f32,
}

impl TableLine {
    pub(crate) fn extra(self, previous: Option<(u32, u32)>) -> f32 {
        if previous == Some(self.table) {
            0.0
        } else {
            self.frame + self.repeat
        }
    }
}

/// Emit measured row groups and cell-text ranges using source descendant addresses.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(in crate::linebreak) fn emit(cx: &mut Ctx<'_>, atom: &mut u32) {
    let table = cx
        .tables
        .get(&(cx.block, *atom))
        .copied()
        .filter(|table| table.is_valid());
    let Some(table) = table else {
        cx.missing_geometry = true;
        #[cfg(all(debug_assertions, feature = "trace_logs"))]
        tracing::trace!(block = cx.block, atom = *atom, "Missing table geometry");
        return;
    };
    super::super::flush_anchors(cx);
    let notes = cx.note_index;
    append(&mut cx.flow, cx.block, table, |id| notes.get(id).copied());
    *atom = table.end;
}

/// Append a valid table's parts as flow lines charged its page-local decoration.
pub(in crate::linebreak) fn append(
    flow: &mut super::super::Flow,
    block: u32,
    table: &super::TableGeometry,
    note: impl Fn(&str) -> Option<u32>,
) {
    for part in &table.parts {
        let line = flow.lines.len();
        flow.table_lines.insert(
            line,
            TableLine {
                table: (block, table.atom),
                frame: table.frame + table.margin_top + table.margin_bottom,
                repeat: part.repeat,
            },
        );
        flow.lines.push(FlowLine {
            height: part.height,
            block,
            atom: part.start,
            flags: 0,
        });
        for id in &part.notes {
            if let Some(note) = note(id.as_str()) {
                flow.notes_at
                    .push((u32::try_from(line).unwrap_or(u32::MAX), note));
                #[cfg(all(debug_assertions, feature = "trace_logs"))]
                tracing::trace!(block, atom = part.start, line, note, "table note owner");
            }
        }
        #[cfg(all(debug_assertions, feature = "trace_logs"))]
        tracing::trace!(
            block,
            start = part.start,
            end = part.end,
            height = part.height,
            repeat = part.repeat,
            "table flow unit"
        );
    }
}
