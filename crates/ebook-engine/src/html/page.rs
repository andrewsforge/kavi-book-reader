//! Ready page HTML with compact source maps, and the bounded prepared window.
//!
//! A page is composed only from Rust-selected fragments: finalized body and note
//! lines, block objects and table parts. The browser applies these boundaries;
//! it never selects page content, crops a cloned note or reads the full source.

mod compose;
mod window;

pub use compose::{Body, Composer, Footer, Lines, TablePart};
pub use window::Window;

use crate::paginate::Page;
use crate::source::{Address, Scope, SourceIndex, SourceRange};

/// What a mapped source interval presents in the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Visible original text; offsets inside it map one-to-one.
    Text,
    /// One collapsible whitespace unit rendered as a single space.
    Space,
    /// Consumed source with no rendered text: a line-boundary space or break.
    Hidden,
    /// Note-reference marker text.
    Marker,
    /// An image or other object without text.
    Object,
    /// An explicit source line break.
    Break,
    /// Repeated table-header text: presentation only, never a search hit.
    Decoration,
}

/// One source interval written in `textContent` order.
#[derive(Clone, Copy, Debug)]
pub struct Piece {
    /// Original half-open coverage.
    pub source: SourceRange,
    /// UTF-16 code units of rendered text.
    pub units: u32,
    /// Presentation kind.
    pub kind: Kind,
}

/// A source interval and its half-open UTF-16 range in the column's `textContent`
/// (body content followed by the footer).
#[derive(Clone, Copy, Debug)]
pub struct MapEntry {
    /// Original half-open coverage.
    pub source: SourceRange,
    /// Local UTF-16 start and end.
    pub local: (u32, u32),
    /// Presentation kind.
    pub kind: Kind,
    /// Source note ordinal and presentation occurrence of a footer fragment.
    pub note: Option<(u32, usize)>,
}

/// One finalized page as ready HTML for a `.kavi-col`.
#[derive(Clone, Debug)]
pub struct ReadyPage {
    /// Allocation index of the page.
    pub index: usize,
    /// Inner HTML of `.kavi-content.page`.
    pub content: String,
    /// Inner HTML of `.kavi-foot`; empty without footnotes.
    pub foot: String,
    /// Source map in local order.
    pub map: Vec<MapEntry>,
    /// Case-preserving history anchor of the visible body.
    pub anchor: String,
}

type AddressRecord = (u64, u32, u32, usize);

fn address_record(address: Address) -> AddressRecord {
    let scope = match address.scope {
        Scope::Body => 0,
        Scope::Note(note) => u64::from(note) + 1,
    };
    (scope, address.block, address.atom, address.byte)
}

const fn kind_code(kind: Kind) -> u8 {
    match kind {
        Kind::Text => 0,
        Kind::Space => 1,
        Kind::Hidden => 2,
        Kind::Marker => 3,
        Kind::Object => 4,
        Kind::Break => 5,
        Kind::Decoration => 6,
    }
}

impl serde::Serialize for MapEntry {
    /// Positional `[start, end, from, to, kind, note, occurrence]`; addresses are
    /// `[scope, block, atom, byte]` with scope 0 for body and `n + 1` for note `n`.
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        (
            address_record(self.source.start),
            address_record(self.source.end),
            self.local.0,
            self.local.1,
            kind_code(self.kind),
            self.note.map(|(note, _)| note),
            self.note.map(|(_, occurrence)| occurrence),
        )
            .serialize(serializer)
    }
}

impl serde::Serialize for ReadyPage {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct as _;
        let mut out = serializer.serialize_struct("ReadyPage", 5)?;
        out.serialize_field("index", &self.index)?;
        out.serialize_field("content", &self.content)?;
        out.serialize_field("foot", &self.foot)?;
        out.serialize_field("map", &self.map)?;
        out.serialize_field("anchor", &self.anchor)?;
        out.end()
    }
}

/// ECMAScript `\s`, the whitespace set of the existing history anchor.
pub(crate) const fn ecma_space(ch: char) -> bool {
    matches!(ch, '\u{9}'..='\u{d}' | ' ' | '\u{a0}' | '\u{1680}'
        | '\u{2000}'..='\u{200a}' | '\u{2028}' | '\u{2029}' | '\u{202f}'
        | '\u{205f}' | '\u{3000}' | '\u{feff}')
}

/// Case-preserving history anchor of a page's visible body.
///
/// Concatenates the original text of the body fragments' source ranges, which
/// exclude repeated table headers and footers, then collapses ECMAScript
/// whitespace once, trims and keeps at most 300 scalars. A body-empty page has
/// an empty anchor.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
#[must_use]
pub fn anchor(index: &SourceIndex, page: &Page) -> String {
    let mut out = String::new();
    let mut space = false;
    let mut scalars = 0;
    'fragments: for fragment in &page.body {
        let (Some(start), Some(end)) = (
            index.text_offset(fragment.source.start),
            index.text_offset(fragment.source.end),
        ) else {
            continue;
        };
        for ch in index.text.get(start..end).unwrap_or_default().chars() {
            if ecma_space(ch) {
                space = !out.is_empty();
                continue;
            }
            if space {
                if scalars == 300 {
                    break 'fragments;
                }
                out.push(' ');
                scalars += 1;
                space = false;
            }
            if scalars == 300 {
                break 'fragments;
            }
            out.push(ch);
            scalars += 1;
        }
    }
    out
}
