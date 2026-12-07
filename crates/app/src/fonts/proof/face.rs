//! Certification of one catalogue face from the exact bytes the asset route offers.

use super::{cmap, gsub, receipt, text};
use ebook_engine::html::units::{UNIT_CLOSE, UNIT_OPEN};
use ebook_engine::metrics::units::UnitInput;
use ttf_parser::{Face, Tag};

/// Tables whose rendering this proof does not model.
const UNSUPPORTED: &[Tag] = &[
    // A variable instance is selected by matching, not by exact descriptors.
    Tag::from_bytes(b"fvar"),
    // Color and bitmap outlines are skipped by the renderer for ordinary text.
    Tag::from_bytes(b"COLR"),
    Tag::from_bytes(b"CPAL"),
    Tag::from_bytes(b"CBDT"),
    Tag::from_bytes(b"CBLC"),
    Tag::from_bytes(b"EBDT"),
    Tag::from_bytes(b"EBLC"),
    Tag::from_bytes(b"sbix"),
    Tag::from_bytes(b"SVG "),
    // AAT substitution replaces the analysed GSUB shaping.
    Tag::from_bytes(b"morx"),
    Tag::from_bytes(b"mort"),
];

/// Exact bytes and repertoire coverage of one certified catalogue face.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Certified {
    /// Catalogue resource key, an opaque digest; never a path.
    pub key: String,
    /// SHA-256 of the exact bytes the asset route offers under the key.
    pub digest: [u8; 32],
    /// Code points the face renders alone.
    coverage: cmap::Coverage,
}

impl Certified {
    /// Certify the exact bytes of one resource, or `None` for a face outside the
    /// supported class: variable, color, bitmap, AAT, malformed or undecided shaping.
    pub(super) fn certify(key: &str, bytes: &[u8]) -> Option<Self> {
        let face = Face::parse(bytes, 0).ok()?;
        let raw = face.raw_face();
        if UNSUPPORTED.iter().any(|tag| raw.table(*tag).is_some())
            || (face.tables().glyf.is_none() && face.tables().cff.is_none())
            // An existing layout table the parser rejected is unknown shaping.
            || (raw.table(Tag::from_bytes(b"GSUB")).is_some() && face.tables().gsub.is_none())
        {
            return None;
        }
        let (coverage, inputs) = cmap::agree(&face)?;
        gsub::agrees(&face, &inputs)?;
        Some(Self {
            key: key.to_owned(),
            digest: receipt::digest(bytes),
            coverage,
        })
    }

    /// Whether a plain single-script unit is rendered by this face alone.
    pub(super) fn covers(&self, input: &UnitInput) -> bool {
        input
            .html
            .strip_prefix(UNIT_OPEN)
            .and_then(|html| html.strip_suffix(UNIT_CLOSE))
            .is_some_and(|inner| text::certified(inner, &self.coverage))
    }
}
