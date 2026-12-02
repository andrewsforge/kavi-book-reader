//! Finalized addressed page records, their allocation state and their compact
//! completed-result serialization.

use crate::linebreak::notes::Occurrence;
use crate::source::{Address, Scope, SourceRange};

/// What one body fragment presents.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Content {
    /// Consecutive text lines and fixed-height text boxes, possibly across blocks.
    Text,
    /// One block image or cover.
    Object,
    /// Consecutive row groups or cell ranges of one measured table.
    Table {
        /// Table identity: its body block…
        block: u32,
        /// …and first descendant atom, as keyed by the measured geometry.
        atom: u32,
        /// Whether this fragment is charged the repeated header height.
        repeat: bool,
    },
}

/// Consecutive flow lines of one content kind on one page.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fragment {
    /// Presented content kind.
    pub content: Content,
    /// First flow line of the fragment.
    pub first_line: usize,
    /// Flow line past the fragment's last line (exclusive).
    pub last_line: usize,
    /// Canonical body coverage, ending at the next flow unit or at the body EOF.
    pub source: SourceRange,
    /// Allocated height, including the table decoration charged on this page.
    pub height: f32,
}

/// A footnote fragment in the page footer: lines `[line_from, line_to)` of one
/// source note (P-008: the tail of a long footnote continues in the footers of
/// subsequent pages).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NoteFrag {
    /// Source note ordinal in `Document::notes`.
    pub note: u32,
    /// Identity of the triggering presentation, preserved through carried fragments.
    pub occurrence: Occurrence,
    /// First note line on this page.
    pub line_from: u32,
    /// Note line past the last one on this page (exclusive).
    pub line_to: u32,
    /// Canonical note coverage of these lines when the flow retains the note's
    /// addressed layout; synchronous height-only flows have none.
    pub source: Option<SourceRange>,
}

/// A finalized page: its body line range, addressed fragments and footer.
///
/// Serializes as a compact positional record of addresses and heights for the
/// completed-result cache. Decoding rejects unknown codes, reversed line or source
/// ranges, mixed-scope ranges, negative or non-finite geometry and body fragments
/// that do not partition the page's lines and source in order.
#[derive(Clone, Debug, PartialEq)]
pub struct Page {
    /// Zero-based position in allocation order.
    pub index: usize,
    /// First body flow line; equals `last_line` on a footer-only page.
    pub first_line: usize,
    /// Index of the line past the last one on the page (exclusive).
    pub last_line: usize,
    /// Y of the page's top edge in document coordinates.
    pub top: f32,
    /// Height actually occupied by the page.
    pub height: f32,
    /// Canonical body coverage. A footer-only page has an empty range at the next
    /// body unit, or at the body EOF address after the last body line.
    pub source: SourceRange,
    /// Addressed body, object and table fragments in flow order; empty on a
    /// footer-only page.
    pub body: Vec<Fragment>,
    /// Footer footnote fragments (empty — no footer).
    pub notes: Vec<NoteFrag>,
}

impl Page {
    /// Number of body flow lines on the page.
    #[must_use]
    pub const fn line_count(&self) -> usize {
        self.last_line - self.first_line
    }
}

/// Allocation state of one requested page index.
#[derive(Clone, Copy, Debug)]
pub enum PageState<'a> {
    /// More body input or note carry is required before this page is final.
    Pending,
    /// The page is finalized and never changes within its layout revision.
    Ready(&'a Page),
    /// Verified EOF: body input is exhausted, the notes are drained and fewer
    /// pages exist.
    End,
    /// Allocation stopped on invalid input; no further page becomes ready.
    Failed,
}

/// Why an allocation step stopped before consuming its available input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    /// The owner cancelled before the next page transition.
    Cancelled,
    /// A referenced note has neither retained lines nor synchronous heights.
    MissingNote,
}

impl std::fmt::Display for Stop {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str(match self {
            Self::Cancelled => "Page allocation cancelled",
            Self::MissingNote => "Referenced note has no allocated lines",
        })
    }
}

impl std::error::Error for Stop {}

/// Scope code (0 body, `n + 1` note `n`), block, atom and byte of an address.
type AddressRecord = (u64, u32, u32, usize);
/// Inclusive start and exclusive end of a source range.
type RangeRecord = (AddressRecord, AddressRecord);
/// Content code (0 text, 1 object, 2 table, 3 table charged its repeated header),
/// table block, table atom, first line, end line, source and height.
type FragmentRecord = (u8, u32, u32, usize, usize, RangeRecord, f32);
/// Note, occurrence, first line, end line and optional source.
type NoteRecord = (u32, usize, u32, u32, Option<RangeRecord>);

/// Positional form of one page: index, first line, end line, top, height,
/// source, body fragments and footer fragments. It stores source addresses and
/// measured heights only, never source text or page HTML.
#[derive(serde::Serialize, serde::Deserialize)]
struct PageRecord(
    usize,
    usize,
    usize,
    f32,
    f32,
    RangeRecord,
    Vec<FragmentRecord>,
    Vec<NoteRecord>,
);

fn address_record(address: Address) -> AddressRecord {
    let scope = match address.scope {
        Scope::Body => 0,
        Scope::Note(note) => u64::from(note) + 1,
    };
    (scope, address.block, address.atom, address.byte)
}

fn range_record(range: SourceRange) -> RangeRecord {
    (address_record(range.start), address_record(range.end))
}

fn address_of((scope, block, atom, byte): AddressRecord) -> Option<Address> {
    let scope = match scope {
        0 => Scope::Body,
        code => Scope::Note(u32::try_from(code - 1).ok()?),
    };
    Some(Address {
        scope,
        block,
        atom,
        byte,
    })
}

fn range_of((start, end): RangeRecord) -> Option<SourceRange> {
    let range = SourceRange {
        start: address_of(start)?,
        end: address_of(end)?,
    };
    (range.start.scope == range.end.scope && range.start <= range.end).then_some(range)
}

/// Body fragments partition the page's lines in order, and their sources chain
/// from the page's start to its end; an empty body has an empty line range.
fn partitions(page: &Page) -> bool {
    let (Some(first), Some(last)) = (page.body.first(), page.body.last()) else {
        return page.first_line == page.last_line && page.source.start == page.source.end;
    };
    first.first_line == page.first_line
        && last.last_line == page.last_line
        && first.source.start == page.source.start
        && last.source.end == page.source.end
        && page.body.windows(2).all(|pair| {
            pair[0].last_line == pair[1].first_line && pair[0].source.end == pair[1].source.start
        })
}

impl From<&Page> for PageRecord {
    fn from(page: &Page) -> Self {
        let body = page
            .body
            .iter()
            .map(|fragment| {
                let (code, block, atom) = match fragment.content {
                    Content::Text => (0, 0, 0),
                    Content::Object => (1, 0, 0),
                    Content::Table {
                        block,
                        atom,
                        repeat,
                    } => (2 + u8::from(repeat), block, atom),
                };
                (
                    code,
                    block,
                    atom,
                    fragment.first_line,
                    fragment.last_line,
                    range_record(fragment.source),
                    fragment.height,
                )
            })
            .collect();
        let notes = page
            .notes
            .iter()
            .map(|note| {
                (
                    note.note,
                    note.occurrence.0,
                    note.line_from,
                    note.line_to,
                    note.source.map(range_record),
                )
            })
            .collect();
        Self(
            page.index,
            page.first_line,
            page.last_line,
            page.top,
            page.height,
            range_record(page.source),
            body,
            notes,
        )
    }
}

impl TryFrom<PageRecord> for Page {
    type Error = &'static str;

    fn try_from(record: PageRecord) -> Result<Self, Self::Error> {
        const INVALID: &str = "invalid page record";
        let PageRecord(index, first_line, last_line, top, height, source, body, notes) = record;
        let body = body
            .into_iter()
            .map(|(code, block, atom, first, last, source, height)| {
                let content = match code {
                    0 => Content::Text,
                    1 => Content::Object,
                    2 | 3 => Content::Table {
                        block,
                        atom,
                        repeat: code == 3,
                    },
                    _ => return None,
                };
                if first > last || !height.is_finite() || height < 0.0 {
                    return None;
                }
                Some(Fragment {
                    content,
                    first_line: first,
                    last_line: last,
                    source: range_of(source)?,
                    height,
                })
            })
            .collect::<Option<Vec<_>>>()
            .ok_or(INVALID)?;
        let notes = notes
            .into_iter()
            .map(|(note, occurrence, line_from, line_to, source)| {
                if line_from > line_to {
                    return None;
                }
                Some(NoteFrag {
                    note,
                    occurrence: Occurrence(occurrence),
                    line_from,
                    line_to,
                    source: match source {
                        Some(range) => Some(range_of(range)?),
                        None => None,
                    },
                })
            })
            .collect::<Option<Vec<_>>>()
            .ok_or(INVALID)?;
        if first_line > last_line
            || !top.is_finite()
            || !height.is_finite()
            || top < 0.0
            || height < 0.0
        {
            return Err(INVALID);
        }
        let page = Self {
            index,
            first_line,
            last_line,
            top,
            height,
            source: range_of(source).ok_or(INVALID)?,
            body,
            notes,
        };
        if partitions(&page) {
            Ok(page)
        } else {
            Err(INVALID)
        }
    }
}

impl serde::Serialize for Page {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        PageRecord::from(self).serialize(serializer)
    }
}

impl<'de> serde::Deserialize<'de> for Page {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Self::try_from(PageRecord::deserialize(deserializer)?).map_err(serde::de::Error::custom)
    }
}
