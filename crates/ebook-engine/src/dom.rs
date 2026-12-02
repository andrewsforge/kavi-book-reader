//! The document model — a single typed tree for all formats
//! (FB2 for now; EPUB/FB3 reuse the same types).
//!
//! The idea is the same as `lvtinydom` in crengine: format parsers normalize
//! the book into one tree, and layout/pagination work only with it and do not know
//! which format it came from.

use std::collections::BTreeMap;

/// The whole book.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Document {
    /// Metadata (title, authors, language, …).
    pub meta: Metadata,
    /// The book's main flow.
    pub body: Vec<Block>,
    /// The book's table of contents from a reliable format source.
    ///
    /// For FB2 this is the `<section><title>` tree; for EPUB it is the publisher's
    /// `nav.xhtml`/`toc.ncx` or a plan-approved fallback. An empty list means
    /// the format did not provide a table of contents in the current iteration.
    pub toc: Vec<TocEntry>,
    /// Footnotes: id -> contents (in FB2, a separate `<body name="notes">`).
    pub notes: Vec<NoteSection>,
    /// Embedded images: id (without the leading `#`) -> resource.
    pub images: BTreeMap<String, Image>,
    /// CSS stylesheets from the book (EPUB) bound to a fragment (the index of the
    /// top-level section = spine-item): a chapter's sheet applies only to its
    /// blocks (per-fragment scoping, mirroring crengine's `DocFragment` stack).
    /// Empty for FB2/FB3.
    pub stylesheets: Vec<(u32, String)>,
    /// The book contains class/style attributes on inline nodes or style= on
    /// blocks: the inline cascade is not implemented — a verdict input (fallback).
    pub inline_styled: bool,
}

/// A table-of-contents entry tied to an anchor within the book's HTML representation.
///
/// `href` holds a ready-to-use navigation link: for FB2 it is `#<id>`; for EPUB,
/// in later tickets, it is a normalized path or a path with a fragment.
/// `level` starts at 1 and reflects logical nesting, not the HTML tag.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TocEntry {
    /// The entry's text, without footnote numbers or images.
    pub title: String,
    /// Anchor for jumping to the table-of-contents entry.
    pub href: String,
    /// Logical nesting level: the top level equals 1.
    pub level: u8,
}

impl Document {
    /// Find an image by a link of the form `#id` or `id`.
    #[must_use]
    pub fn image(&self, href: &str) -> Option<&Image> {
        self.images.get(href.trim_start_matches('#'))
    }

    /// Find a footnote by a link of the form `#id` or `id`.
    #[must_use]
    pub fn note(&self, href: &str) -> Option<&NoteSection> {
        let id = href.trim_start_matches('#');
        self.notes.iter().find(|n| n.id == id)
    }
}

/// An embedded image (decoded bytes).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Image {
    pub media_type: String,
    pub data: Vec<u8>,
}

/// A block of footnotes/comments.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NoteSection {
    pub id: String,
    pub title: Vec<Line>,
    pub content: Vec<Block>,
}

// ───────────────────────────── metadata ─────────────────────────────

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Metadata {
    pub title: Option<String>,
    pub authors: Vec<Author>,
    pub lang: Option<String>,
    pub genres: Vec<String>,
    pub sequence: Option<Sequence>,
    /// Annotation (may contain paragraphs).
    pub annotation: Vec<Block>,
    /// Link to the cover image (`#id`).
    pub cover_href: Option<String>,
    pub year: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Author {
    pub first_name: Option<String>,
    pub middle_name: Option<String>,
    pub last_name: Option<String>,
    pub nickname: Option<String>,
}

impl Author {
    /// Human-readable name: "First Middle Last" or the nickname.
    #[must_use]
    pub fn display_name(&self) -> String {
        let parts: Vec<&str> = [&self.first_name, &self.middle_name, &self.last_name]
            .into_iter()
            .filter_map(|p| p.as_deref())
            .filter(|s| !s.is_empty())
            .collect();
        if parts.is_empty() {
            self.nickname.clone().unwrap_or_default()
        } else {
            parts.join(" ")
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Sequence {
    pub name: String,
    pub number: Option<u32>,
}

// ─────────────────────────── block elements ──────────────────────────

/// A line of text (for example, a single `<p>` inside a heading or stanza).
pub type Line = Vec<Inline>;

#[derive(Debug, Clone, PartialEq)]
pub enum Block {
    /// Section/chapter; may be nested.
    Section(Section),
    /// Paragraph.
    Paragraph(Line),
    /// Subtitle (`<subtitle>`).
    Subtitle(Line),
    /// Empty separator line (`<empty-line/>`).
    EmptyLine,
    /// Quotation (`<cite>`, a block).
    Cite(Vec<Self>),
    /// Epigraph.
    Epigraph(Vec<Self>),
    /// Poem.
    Poem(Poem),
    /// Block-level image.
    Image { href: String },
    /// Declared reading cover: one contained page, or proportional text width in scroll mode.
    Cover { href: String },
    /// Table (`<table>`).
    Table(Table),
    /// A block with author-defined style coordinates (EPUB): the source tag,
    /// classes and id of the leaf node — the CSS cascade's input; `html.rs` renders
    /// the source tag. Not created for FB2/FB3 (their styles are the base sheet).
    Styled { key: StyleKey, inner: Box<Self> },
}

/// A block's style coordinates in the HTML output tree (the P-007 cascade's input).
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct StyleKey {
    /// The source tag in lowercase (p, h1, li, pre, blockquote, …).
    pub tag: String,
    /// The class attribute as in the source (empty means none).
    pub classes: String,
    /// The id attribute (empty means none).
    pub id: String,
}

/// A section: an optional heading and epigraphs, then the content.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Section {
    pub id: Option<String>,
    /// Section heading — several lines (each `<p>` inside `<title>`).
    pub title: Vec<Line>,
    pub epigraphs: Vec<Block>,
    /// Content: paragraphs, nested sections, etc.
    pub children: Vec<Block>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Poem {
    pub title: Vec<Line>,
    pub epigraphs: Vec<Block>,
    pub stanzas: Vec<Stanza>,
    /// Text authors (`<text-author>`).
    pub text_authors: Vec<Line>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Stanza {
    /// Stanza title (`<title>`), if any.
    pub title: Vec<Line>,
    /// Verse lines (`<v>`).
    pub verses: Vec<Line>,
}

/// Table: rows -> cells.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Table {
    pub rows: Vec<TableRow>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct TableRow {
    pub cells: Vec<TableCell>,
}

/// A table cell (`<td>`/`<th>`), with spanning and alignment.
#[derive(Debug, Clone, PartialEq)]
pub struct TableCell {
    /// `<th>` (header) versus `<td>`.
    pub header: bool,
    pub colspan: u32,
    pub rowspan: u32,
    /// Alignment (`left`/`right`/`center`), if specified.
    pub align: Option<String>,
    pub content: Line,
}

impl Default for TableCell {
    fn default() -> Self {
        Self {
            header: false,
            colspan: 1,
            rowspan: 1,
            align: None,
            content: Vec::new(),
        }
    }
}

// ────────────────────────── inline elements ─────────────────────────

#[derive(Debug, Clone, PartialEq)]
pub enum Inline {
    Text(String),
    /// `<emphasis>` — italic.
    Emphasis(Vec<Self>),
    /// `<strong>` — bold.
    Strong(Vec<Self>),
    Strikethrough(Vec<Self>),
    Underline(Vec<Self>),
    Subscript(Vec<Self>),
    Superscript(Vec<Self>),
    Code(Vec<Self>),
    /// A named FB2 style (`<style name="…">`) — rendered as `<span class>`.
    Styled {
        name: String,
        content: Vec<Self>,
    },
    /// A link (including a footnote `type="note"`).
    Link {
        href: String,
        kind: LinkKind,
        content: Vec<Self>,
    },
    /// An inline image.
    Image {
        href: String,
    },
    /// A line break.
    LineBreak,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkKind {
    /// A footnote (`<a type="note">`).
    Note,
    /// A link within the book (`#id`).
    Internal,
    /// An external link (http…).
    External,
}
