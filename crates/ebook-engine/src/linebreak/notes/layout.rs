//! Encounter-local note units, object binding and shared line generation.

use super::{native, Error, Faces, NoteLayout};
use crate::html::{units::UnitEmitter, IndexedHtml};
use crate::linebreak::cursor::text::{Entry, Layout, Paragraph, Step};
use crate::linebreak::line::Line;
use crate::linebreak::{ImageGeometry, NOTE_FAMILY};
use crate::metrics::units::{UnitExtent, UnitMetrics};
use crate::metrics::FontMetrics;
use crate::source::text::units::{units, UnitKind};
use crate::source::{AtomKind, Scope, SourceRange};

/// One referenced note with native unit extents, ready for the shared generator.
///
/// Preparation touches only the indexed note. Its units retain the source's
/// flattened presentation, including formatted markers and separators.
pub struct Prepared {
    note: u32,
    source: SourceRange,
    entries: Vec<Entry>,
    /// Measured note line step; every note line, including an empty note's, is at least this tall.
    minimum: f32,
    layout: Layout,
}

impl Prepared {
    /// Prepare one encountered note from the accepted glyph tables and bind objects
    /// by their canonical ranges.
    ///
    /// Text units receive native advances; vertical line boxes use the exact measured
    /// note line step, and images keep their explicit extents, as for body text.
    ///
    /// # Errors
    /// Rejects unknown notes, invalid styles, a missing measured note line step and
    /// objects without matching geometry.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(level = "trace", skip_all)
    )]
    pub fn new(
        source: &IndexedHtml,
        note: u32,
        emitter: &mut UnitEmitter<'_, '_>,
        metrics: &FontMetrics,
        faces: &mut Faces,
        width: f32,
        images: &[ImageGeometry],
    ) -> Result<Self, Error> {
        let index = &source.index;
        let block = index
            .block_index(Scope::Note(note), 0)
            .ok_or(Error::Source)?;
        let element = index.blocks[block].element;
        let range = index.element_range(element).ok_or(Error::Source)?;
        let style = emitter.style(element, true).map_err(|_| Error::Geometry)?;
        // The note face is requested with exactly this size and spacing; a missing
        // measured step fails like any other missing metric.
        let spacing = style
            .line_height_factor
            .unwrap_or(style.line_height / style.font_size);
        let minimum = metrics
            .extra
            .iter()
            .find(|face| {
                face.family == NOTE_FAMILY
                    && face.size.to_bits() == style.font_size.to_bits()
                    && face.weight == style.weight
                    && face.italic == style.italic
                    && face.css_line_height.to_bits() == spacing.to_bits()
            })
            .map(|face| face.line_height)
            .filter(|step| step.is_finite() && *step > 0.0)
            .ok_or(Error::Metrics)?;
        // The legacy image probe strips the marker, and the synchronous note path
        // measured only its text, so marker images keep zero extent.
        let marker = index
            .elements
            .get(element + 1)
            .filter(|marker| {
                marker.parent == Some(element)
                    && marker.tag == "sup"
                    && marker.classes == "note-num"
            })
            .and_then(|_| index.element_range(element + 1));
        let atoms = index.atoms(block).ok_or(Error::Source)?;
        let units = units(index, block).ok_or(Error::Source)?;
        let mut entries = Vec::with_capacity(units.len());
        for unit in units {
            let object = match unit.kind {
                UnitKind::Break => None,
                UnitKind::Object => {
                    let atom = atoms
                        .get(unit.source.start.atom as usize)
                        .ok_or(Error::Source)?;
                    let empty = UnitExtent {
                        advance: 0.0,
                        ascent: 0.0,
                        descent: 0.0,
                    };
                    Some(if atom.kind == AtomKind::Terminal && atom.text.is_empty() {
                        empty
                    } else if let Some(image) = images
                        .iter()
                        .find(|image| image.note == Some(note) && image.source == Some(unit.source))
                    {
                        UnitExtent {
                            advance: image.width,
                            ascent: image.above,
                            descent: image.below,
                        }
                    } else if marker.is_some_and(|marker| {
                        marker.start <= unit.source.start && unit.source.end <= marker.end
                    }) {
                        empty
                    } else {
                        return Err(Error::Source);
                    })
                }
                _ => Some(
                    native::extent(index, emitter, metrics, faces, &unit)
                        .map_err(|_| Error::Source)?,
                ),
            };
            entries.push(Entry {
                unit,
                input: None,
                object,
                note: None,
            });
        }
        #[cfg(all(debug_assertions, feature = "trace_logs"))]
        tracing::debug!(note, units = entries.len(), minimum, "Note source prepared");
        Ok(Self {
            note,
            source: range,
            entries,
            minimum,
            layout: Layout {
                width: width - style.horizontal_inset(),
                indent: style.text_indent,
                // The glyph tables give the line box, not its baseline split.
                strut: UnitExtent {
                    advance: 0.0,
                    ascent: minimum,
                    descent: 0.0,
                },
                before: style.before(),
                after: style.after(),
                align: style.align,
            },
        })
    }

    /// Generate addressed lines with the shared generator.
    ///
    /// Cancellation is checked before each bounded shared-generator step.
    /// Empty notes retain one note line and their final box spacing.
    ///
    /// # Errors
    /// Rejects invalid geometry or a cancelled owner.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(level = "trace", skip_all)
    )]
    pub fn finish(self, cancelled: impl Fn() -> bool) -> Result<NoteLayout, Error> {
        let minimum = self.minimum;
        let mut paragraph =
            Paragraph::new(self.entries, self.layout).map_err(|_| Error::Geometry)?;
        // Every textual unit carries native geometry, so no browser metric is consulted.
        let unmeasured = UnitMetrics::default();
        let mut lines = Vec::new();
        loop {
            match paragraph
                .advance(&unmeasured, cancelled())
                .map_err(|_| Error::Metrics)?
            {
                Step::Progress => {}
                Step::NeedMetrics => return Err(Error::Metrics),
                Step::Cancelled => return Err(Error::Cancelled),
                Step::Line(mut line) => {
                    // Image extents come from a measured line box that already holds the
                    // note strut, so a line needs max(step, above + below), as before.
                    let entries = paragraph.entries();
                    let (above, below) = line
                        .runs
                        .iter()
                        .filter_map(|run| entries.get(run.unit))
                        .filter(|entry| entry.unit.kind == UnitKind::Object)
                        .filter_map(|entry| entry.object)
                        .fold((0.0_f32, 0.0_f32), |(above, below), extent| {
                            (above.max(extent.ascent), below.max(extent.descent))
                        });
                    line.height = minimum.max(above + below);
                    // Like body lines, native note lines leave their baseline split unknown.
                    line.ascent = None;
                    line.descent = None;
                    lines.push(line);
                }
                Step::Done => break,
            }
        }
        if lines.is_empty() {
            lines.push(Line {
                source: self.source,
                runs: Vec::new(),
                notes: Vec::new(),
                advance: 0.0,
                offset: self.layout.indent,
                ascent: None,
                descent: None,
                height: minimum,
                before: self.layout.before,
                after: self.layout.after,
                final_line: true,
                explicit_break: false,
            });
        }
        #[cfg(all(debug_assertions, feature = "trace_logs"))]
        tracing::debug!(note = self.note, lines = lines.len(), source = ?self.source, minimum,
            "Addressed note layout retained");
        NoteLayout::new(self.note, lines)
    }
}
