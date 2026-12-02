//! Resumable complete-unit metric adapter to the shared greedy line generator.

use super::super::atoms::{INLINE_IMAGE, SP_BREAK, SP_NONE, SP_STICKY};
use super::super::line::greedy::{groups, Greedy, Item, BREAK};
use super::super::line::{Line, NoteReference, Run};
use crate::metrics::units::{UnitExtent, UnitInput, UnitMetrics};
use crate::source::text::units::{TextUnit, UnitKind};
use crate::source::text::SP_PRESERVED;
use crate::source::SourceRange;
use crate::style::TextAlign;

/// One encountered source unit and its metric demand.
pub struct Entry {
    /// Complete source unit, never split at styling boundaries.
    pub unit: TextUnit,
    /// Shared-emitter HTML for browser-measured textual units; absent for objects,
    /// breaks and natively measured note text.
    pub input: Option<UnitInput>,
    /// Explicit geometry supplied without a browser measurement: an object's
    /// extents, or a note unit measured from the native glyph tables.
    pub object: Option<UnitExtent>,
    /// Resolved source note ordinal, when this unit is a note reference.
    pub note: Option<u32>,
}

/// Resolved paragraph geometry supplied by the shared style and metric owners.
#[derive(Clone, Copy)]
pub struct Layout {
    /// Available text width after container insets.
    pub width: f32,
    /// First-line indentation.
    pub indent: f32,
    /// Actual measured base line box above and below its baseline; advance is ignored.
    pub strut: UnitExtent,
    /// Vertical paragraph costs, applied once at the first/last line.
    pub before: f32,
    pub after: f32,
    /// Native alignment and ordinary-space justification.
    pub align: TextAlign,
}

/// Each call consumes input, emits a line, requests metrics, or terminates.
pub enum Step {
    /// A bounded set of accepted unit metrics was consumed.
    Progress,
    /// Caller must measure missing inputs and resume, without replaying accepted input.
    NeedMetrics,
    /// One finalized line.
    Line(Line),
    /// All source units have been consumed.
    Done,
    /// Owner cancellation is terminal for this paragraph.
    Cancelled,
}

/// One paragraph continuation, shared by body, note and cell text.
pub struct Paragraph {
    entries: Vec<Entry>,
    layout: Layout,
    items: Vec<Item>,
    groups: Vec<f32>,
    greedy: Greedy,
    terminal: bool,
}

impl Paragraph {
    /// Prepare an encountered paragraph without accepting unknown metrics.
    ///
    /// # Errors
    /// Rejects invalid geometry or units crossing semantic paragraphs/source scopes.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn new(entries: Vec<Entry>, layout: Layout) -> Result<Self, &'static str> {
        if !layout.width.is_finite()
            || layout.width <= 0.0
            || !layout.indent.is_finite()
            || !layout.before.is_finite()
            || !layout.after.is_finite()
            || !valid(layout.strut)
            || layout.strut.ascent + layout.strut.descent <= 0.0
        {
            return Err("Invalid paragraph geometry");
        }
        if let Some(first) = entries.first() {
            for entry in &entries {
                let unit = &entry.unit;
                if unit.element != first.unit.element
                    || unit.source.start.scope != first.unit.source.start.scope
                    || unit.source.end.scope != unit.source.start.scope
                    || unit.source.start.block != first.unit.source.start.block
                    || unit.source.end.block != unit.source.start.block
                    || unit.source.end < unit.source.start
                    || if matches!(unit.kind, UnitKind::Break | UnitKind::Object) {
                        entry.input.is_some()
                    } else {
                        // Text needs a browser input or native explicit geometry.
                        entry.input.is_none() && entry.object.is_none()
                    }
                {
                    #[cfg(all(debug_assertions, feature = "trace_logs"))]
                    tracing::warn!(unit = ?unit, first = ?first.unit, input = entry.input.is_some(), "Invalid paragraph entry");
                    return Err("Invalid paragraph unit coverage or metric mode");
                }
            }
            if entries
                .windows(2)
                .any(|pair| pair[0].unit.source.end > pair[1].unit.source.start)
            {
                return Err("Overlapping paragraph units");
            }
        }
        Ok(Self {
            entries,
            layout,
            items: Vec::new(),
            groups: Vec::new(),
            greedy: Greedy::default(),
            terminal: false,
        })
    }

    /// Original units remain available for shared HTML emission and source mapping.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    #[must_use]
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// Release the units after generation, for owners that emit their lines later.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    #[must_use]
    pub fn into_entries(self) -> Vec<Entry> {
        self.entries
    }

    /// Consume at most 128 metrics, or emit one native line after metrics are complete.
    ///
    /// # Errors
    /// Missing/invalid object geometry or invalid supplied metrics terminate the owner.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn advance(
        &mut self,
        metrics: &UnitMetrics,
        cancelled: bool,
    ) -> Result<Step, &'static str> {
        self.advance_with(
            |_, entry| entry.input.as_ref().and_then(|input| metrics.get(input)),
            cancelled,
        )
    }

    /// Consume already-correlated complete-unit measurements in source-unit order.
    ///
    /// Table batches retain direct metric indices for their fixed cell contexts,
    /// avoiding repeated hashing of identical ancestor markup for every line.
    ///
    /// # Errors
    /// Rejects a mismatched count or any invalid measured extent.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn advance_measured(
        &mut self,
        extents: &[UnitExtent],
        cancelled: bool,
    ) -> Result<Step, &'static str> {
        if extents.len() != self.entries.len() {
            return Err("Measured paragraph unit count mismatch");
        }
        self.advance_with(|index, _| extents.get(index).copied(), cancelled)
    }

    fn accept_metrics(
        &mut self,
        measured: &mut impl FnMut(usize, &Entry) -> Option<UnitExtent>,
    ) -> Result<Option<Step>, &'static str> {
        let stop = (self.items.len() + 128).min(self.entries.len());
        while self.items.len() < stop {
            let entry = &self.entries[self.items.len()];
            let extent = if entry.input.is_some() {
                let Some(extent) = measured(self.items.len(), entry) else {
                    return Ok(Some(Step::NeedMetrics));
                };
                extent
            } else if entry.unit.kind == UnitKind::Break {
                UnitExtent {
                    advance: 0.0,
                    ascent: 0.0,
                    descent: 0.0,
                }
            } else {
                let Some(extent) = entry.object else {
                    self.terminal = true;
                    return Err("Missing explicit object geometry");
                };
                extent
            };
            if !valid(extent) {
                self.terminal = true;
                return Err("Invalid paragraph unit metric");
            }
            let kind = match entry.unit.kind {
                UnitKind::Space => SP_BREAK,
                UnitKind::Sticky => SP_STICKY,
                UnitKind::Preserved => SP_PRESERVED,
                UnitKind::Break => BREAK,
                UnitKind::Object => INLINE_IMAGE,
                UnitKind::Text | UnitKind::Marker => SP_NONE,
            };
            self.items.push(Item {
                width: extent.advance,
                above: extent.ascent,
                below: extent.descent,
                kind,
                join_previous: !entry.unit.break_before,
                note: entry.note,
            });
        }
        if self.items.len() < self.entries.len() {
            return Ok(Some(Step::Progress));
        }
        Ok(None)
    }

    fn line(&self, broken: &super::super::line::greedy::Broken) -> Line {
        let leftover = (self.layout.width - broken.indent - broken.advance).max(0.0);
        let spaces = broken
            .runs
            .iter()
            .filter(|&&i| self.items[i].kind == SP_BREAK)
            .count();
        #[allow(
            clippy::cast_precision_loss,
            reason = "paragraph space count fits a CSS advance"
        )]
        let spacing = if self.layout.align == TextAlign::Justify
            && !broken.last
            && !broken.explicit
            && spaces > 0
        {
            leftover / spaces as f32
        } else {
            0.0
        };
        let offset = broken.indent
            + match self.layout.align {
                TextAlign::Right | TextAlign::End => leftover,
                TextAlign::Center => leftover / 2.0,
                _ => 0.0,
            };
        let ascent = self.layout.strut.ascent.max(broken.above);
        let descent = self.layout.strut.descent.max(broken.below);
        let source = SourceRange {
            start: self.entries[broken.start].unit.source.start,
            end: self.entries[broken.end - 1].unit.source.end,
        };
        let mut notes = Vec::new();
        let runs = broken
            .runs
            .iter()
            .map(|&i| {
                let entry = &self.entries[i];
                if let Some(note) = entry.note {
                    notes.push(NoteReference {
                        address: entry.unit.source.start,
                        note,
                    });
                }
                Run {
                    unit: i,
                    source: entry.unit.source,
                    advance: self.items[i].width,
                    spacing: if self.items[i].kind == SP_BREAK {
                        spacing
                    } else {
                        0.0
                    },
                }
            })
            .collect();
        let visible = broken.runs.iter().any(|&i| {
            !self.entries[i].unit.text.is_empty()
                || self.items[i].width > 0.0
                || self.entries[i].unit.kind == UnitKind::Object
        });
        let line = Line {
            source,
            runs,
            notes,
            advance: broken.advance,
            offset,
            ascent: Some(ascent),
            descent: Some(descent),
            height: if !visible && !broken.explicit {
                0.0
            } else {
                ascent + descent
            },
            before: if broken.start == 0 {
                self.layout.before
            } else {
                0.0
            },
            after: if broken.last { self.layout.after } else { 0.0 },
            final_line: broken.last,
            explicit_break: broken.explicit,
        };
        #[cfg(all(debug_assertions, feature = "trace_logs"))]
        tracing::trace!(source = ?line.source, advance = line.advance, height = line.height, runs = line.runs.len(), notes = line.notes.len(), final_line = line.final_line, explicit_break = line.explicit_break, "Addressed text line");
        line
    }

    fn advance_with(
        &mut self,
        mut measured: impl FnMut(usize, &Entry) -> Option<UnitExtent>,
        cancelled: bool,
    ) -> Result<Step, &'static str> {
        if cancelled {
            self.terminal = true;
            return Ok(Step::Cancelled);
        }
        if self.terminal {
            return Ok(Step::Done);
        }
        if let Some(step) = self.accept_metrics(&mut measured)? {
            return Ok(step);
        }
        if self.groups.is_empty() {
            groups(&self.items, &mut self.groups);
        }
        let Some(broken) = self.greedy.next(
            &self.items,
            &self.groups,
            self.layout.width,
            self.layout.indent,
        ) else {
            self.terminal = true;
            return Ok(Step::Done);
        };
        Ok(Step::Line(self.line(&broken)))
    }
}

fn valid(extent: UnitExtent) -> bool {
    [extent.advance, extent.ascent, extent.descent]
        .iter()
        .all(|v| v.is_finite() && *v >= 0.0)
}
