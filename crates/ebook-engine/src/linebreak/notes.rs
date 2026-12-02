//! Encountered note layout through the shared complete-unit generator.
//!
//! Source layouts are retained once per revision. The allocator assigns a
//! separate occurrence when a reference starts another presentation.
//! Note text uses the accepted native glyph tables, like body text.

mod compat;
mod fragments;
mod layout;
mod native;

pub(in crate::linebreak) use compat::note_lines_of;
pub use fragments::{Fragment, NoteLayout, Occurrence};
pub use layout::Prepared;
pub use native::Faces;

/// Invalid note input, missing measurement, or cancelled ownership.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The note or one of its objects has invalid source coverage.
    Source,
    /// Required measured inputs are absent or invalid.
    Metrics,
    /// Native line or paragraph geometry is invalid.
    Geometry,
    /// The operation was cancelled before completing its note layout.
    Cancelled,
}

impl std::fmt::Display for Error {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str(match self {
            Self::Source => "Invalid note source coverage",
            Self::Metrics => "Missing or invalid note measurement",
            Self::Geometry => "Invalid note line geometry",
            Self::Cancelled => "Note layout cancelled",
        })
    }
}

impl std::error::Error for Error {}
