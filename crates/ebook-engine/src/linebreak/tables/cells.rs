//! Table cells use the same measured-unit line generator as body paragraphs.

use crate::linebreak::cursor::text::{Entry, Layout, Paragraph, Step};
use crate::linebreak::line::Line;
use crate::metrics::units::UnitExtent;
use crate::source::{Address, SourceIndex, SourceRange};

/// Finalized source-addressed lines and fixed vertical decoration of one cell.
#[derive(Clone, Debug)]
pub struct CellLines {
    /// Original td/th element.
    pub element: usize,
    /// Cell source range including its empty terminal when applicable.
    pub source: SourceRange,
    /// Finalized native lines, in original source order.
    pub lines: Vec<Line>,
    /// Cell padding/border cost applied on each fragment retaining this cell.
    pub frame: f32,
    /// Explicit minimum cell content height, excluding padding and border.
    pub minimum: f32,
}

/// Missing metrics, invalid source coverage or non-finite cell geometry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Source units do not belong to their indexed cell.
    Source,
    /// A required complete unit has not been measured.
    Metrics,
    /// Measured cell geometry or line input is invalid.
    Geometry,
    /// The owner was cancelled between lines.
    Cancelled,
}

impl std::fmt::Display for Error {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::Source => "Invalid table cell source range",
            Self::Metrics => "Missing table cell unit measurement",
            Self::Geometry => "Invalid table cell line geometry",
            Self::Cancelled => "Table cell layout cancelled",
        })
    }
}
impl std::error::Error for Error {}

impl CellLines {
    /// Generate one encountered cell from verified complete-unit measurements.
    ///
    /// The supplied layout has its actual measured content width and font strut.
    /// No glyph-width sum, browser line search or second line breaker is used.
    ///
    /// # Errors
    /// Rejects missing metrics, foreign units and invalid geometry. Cancellation
    /// is checked before each bounded generator step and after the final line.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn layout(
        index: &SourceIndex,
        element: usize,
        entries: Vec<Entry>,
        layout: Layout,
        decoration: [f32; 2],
        metrics: &[UnitExtent],
        cancelled: impl Fn() -> bool,
    ) -> Result<Self, Error> {
        if index
            .elements
            .get(element)
            .is_none_or(|node| !matches!(node.tag.as_str(), "td" | "th"))
            || decoration
                .iter()
                .any(|value| !value.is_finite() || *value < 0.0)
        {
            return Err(Error::Geometry);
        }
        let source = index.element_range(element).ok_or(Error::Source)?;
        if entries.iter().any(|entry| {
            entry.unit.element != element
                || entry.unit.source.start < source.start
                || entry.unit.source.end > source.end
        }) {
            return Err(Error::Source);
        }
        let mut paragraph = Paragraph::new(entries, layout).map_err(|_| Error::Geometry)?;
        let mut lines = Vec::new();
        loop {
            match paragraph
                .advance_measured(metrics, cancelled())
                .map_err(|_| Error::Geometry)?
            {
                Step::Progress => {}
                Step::NeedMetrics => return Err(Error::Metrics),
                Step::Cancelled => return Err(Error::Cancelled),
                Step::Line(line) => lines.push(line),
                Step::Done => break,
            }
        }
        #[cfg(all(debug_assertions, feature = "trace_logs"))]
        tracing::trace!(
            element,
            lines = lines.len(),
            width = layout.width,
            "Native table cell lines generated"
        );
        Ok(Self {
            element,
            source,
            lines,
            frame: decoration[0],
            minimum: decoration[1],
        })
    }

    /// Height of this cell's original content in a table-fragment source range.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    #[must_use]
    pub fn fragment_height(&self, start: Address, end: Address) -> f32 {
        self.frame
            + self
                .lines
                .iter()
                .filter(|line| line.source.start < end && line.source.end > start)
                .map(|line| line.before + line.height + line.after)
                .sum::<f32>()
                .max(self.minimum)
    }
}
