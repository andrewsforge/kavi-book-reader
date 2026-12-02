//! Export a document through one semantic visitor, with optional source maps.
//!
//! Standalone output remains unannotated. The app uses [`indexed`] after loader
//! normalization; annotations are attributes on existing elements, never new
//! wrappers that would change browser atomization or author style selectors.
//!
//! The index built here also writes single elements back ([`subtree`]): the
//! addressed measurement hosts ([`measurement`]) and the ready pages ([`page`])
//! use the same element records, escaping and resource resolver, never the
//! full-book HTML.

mod inline;
pub mod line;
pub mod measurement;
mod output;
pub mod page;
pub mod subtree;
mod table;
pub mod units;

use crate::dom::{Block, Document, Section, Table};
use crate::source::{Builder, Scope, SourceIndex};
use output::Output;

type ImageUrl<'a> = dyn Fn(&str) -> Option<String> + 'a;

/// Semantic book-body HTML, without app annotations.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
#[must_use]
pub fn to_html(doc: &Document) -> String {
    to_html_blocks(doc)
}

/// Semantic block output from the same tree consumed by native layout.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
#[must_use]
pub fn to_html_blocks(doc: &Document) -> String {
    let mut visitor = Visitor {
        doc,
        out: Output::new(true),
        index: None,
        annotate: false,
        next_element: 0,
        style_ids: None,
        image_url: None,
        cancelled: None,
        cancel_observed: false,
    };
    visitor.document();
    visitor.out.into_string()
}

/// Semantic app output and its matching process-local coordinate index.
#[derive(Debug)]
pub struct IndexedHtml {
    /// Transitional semantic HTML, with element annotations but no new wrappers.
    pub html: String,
    /// Native source records for exactly this output.
    pub index: SourceIndex,
    /// Element-ordered selector IDs, retained only for authored style sheets.
    pub style_ids: Vec<(usize, String)>,
}

/// Emit app HTML and index its original body/note text in the same traversal.
///
/// `data-kavi-node` is an element ordinal within the returned index, not a
/// persistent ID. The caller owns the process-local source identity.
///
/// # Panics
///
/// Panics if the document cannot be represented by `u32` source ordinals.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
#[must_use]
pub fn indexed(doc: &Document) -> IndexedHtml {
    indexed_images(doc, None, true)
}

/// Emit indexed reader HTML with source-owned image URLs supplied by the caller.
///
/// The resolver borrows the loaded resource owner for this traversal only.
/// Missing URLs leave an unresolved image terminal with its original address.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
#[must_use]
pub fn indexed_with_image_urls(doc: &Document, image_url: &ImageUrl<'_>) -> IndexedHtml {
    indexed_images(doc, Some(image_url), true)
}

/// Build the same native coordinates without allocating semantic book HTML.
///
/// # Panics
/// Panics if the document exceeds the source builder's ordinal limits.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
#[must_use]
pub fn index_only(doc: &Document) -> IndexedHtml {
    indexed_images(doc, None, false)
}

/// Emit the same semantic document with an initial ownership marker and cooperative cancellation.
///
/// Returns `None` on cancellation; incomplete markup is never published or cached.
/// The callback is checked between semantic items and bounded text chunks.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
#[must_use]
pub fn try_mapped_with_image_urls(
    doc: &Document,
    image_url: &ImageUrl<'_>,
    prefix: &str,
    cancelled: &dyn Fn() -> bool,
) -> Option<String> {
    let mut visitor = Visitor {
        doc,
        out: Output::prefixed(prefix),
        index: None,
        annotate: true,
        next_element: 0,
        style_ids: None,
        image_url: Some(image_url),
        cancelled: Some(cancelled),
        cancel_observed: false,
    };
    visitor.document();
    if visitor.is_cancelled() {
        None
    } else {
        Some(visitor.out.into_string())
    }
}

fn indexed_images(doc: &Document, image_url: Option<&ImageUrl<'_>>, emit: bool) -> IndexedHtml {
    #[cfg(all(debug_assertions, feature = "trace_logs"))]
    let started = std::time::Instant::now();
    let mut builder = Builder::default();
    let mut visitor = Visitor {
        doc,
        out: Output::new(emit),
        index: Some(&mut builder),
        annotate: true,
        next_element: 0,
        style_ids: (!doc.stylesheets.is_empty()).then(Vec::new),
        image_url,
        cancelled: None,
        cancel_observed: false,
    };
    visitor.document();
    #[cfg(all(debug_assertions, feature = "trace_logs"))]
    tracing::debug!(
        elapsed_us = started.elapsed().as_micros(),
        html_bytes = visitor.out.len(),
        "Indexed HTML emitted"
    );
    let Visitor { out, style_ids, .. } = visitor;
    IndexedHtml {
        html: out.into_string(),
        index: builder.finish(),
        style_ids: style_ids.unwrap_or_default(),
    }
}

struct Visitor<'a> {
    doc: &'a Document,
    out: Output,
    index: Option<&'a mut Builder>,
    annotate: bool,
    next_element: usize,
    style_ids: Option<Vec<(usize, String)>>,
    image_url: Option<&'a ImageUrl<'a>>,
    cancelled: Option<&'a dyn Fn() -> bool>,
    cancel_observed: bool,
}

impl Visitor<'_> {
    fn is_cancelled(&mut self) -> bool {
        self.cancel_observed |= self.cancelled.is_some_and(|cancelled| cancelled());
        self.cancel_observed
    }
    fn document(&mut self) {
        if self.doc.stylesheets.is_empty() {
            self.blocks(&self.doc.body, 2);
        } else {
            for (i, block) in self.doc.body.iter().enumerate() {
                if self.is_cancelled() {
                    return;
                }
                if let Block::Section(section) = block {
                    self.section(section, 2, Some(&format!("frag-{i}")));
                } else {
                    self.blocks(std::slice::from_ref(block), 2);
                }
            }
        }
        self.notes();
    }

    fn start(&mut self, tag: &str, classes: &str, id: &str) {
        self.out.push('<');
        self.out.push_str(tag);
        if let Some(index) = &mut self.index {
            let node = index.begin(tag, classes, id);
            if !id.is_empty() {
                if let Some(ids) = &mut self.style_ids {
                    ids.push((node, id.to_owned()));
                }
            }
        }
        if self.annotate {
            if self.out.is_enabled() {
                self.out.push_str(" data-kavi-node=\"");
                self.out.push_str(&self.next_element.to_string());
                self.out.push('"');
            }
            self.next_element += 1;
        }
    }

    fn attr(&mut self, name: &str, value: &str) {
        self.out.push(' ');
        self.out.push_str(name);
        self.out.push_str("=\"");
        if let Some(out) = self.out.as_mut() {
            escape_attr(value, out);
        }
        self.out.push('"');
    }

    fn open(&mut self, tag: &str, class: &str) {
        self.start(tag, class, "");
        if !class.is_empty() {
            self.attr("class", class);
        }
        self.out.push('>');
    }

    fn close(&mut self, tag: &str) {
        if let Some(index) = &mut self.index {
            index.end();
        }
        self.out.push_str("</");
        self.out.push_str(tag);
        self.out.push('>');
    }

    fn terminal(&mut self, class: &str) {
        self.open("div", class);
        self.close("div");
    }

    fn blocks(&mut self, items: &[Block], level: u8) {
        for block in items {
            if self.is_cancelled() {
                return;
            }
            match block {
                Block::Section(section) => self.section(section, level, None),
                Block::Paragraph(line) => {
                    self.open("p", "");
                    self.inlines(line);
                    self.close("p");
                }
                Block::Subtitle(line) => {
                    self.open("p", "subtitle");
                    self.inlines(line);
                    self.close("p");
                }
                Block::EmptyLine => self.terminal("empty-line"),
                Block::Cite(inner) => {
                    // Flat citation paragraphs remain independently pageable.
                    self.terminal("cite-gap");
                    self.cite_blocks(inner, level);
                    self.terminal("cite-gap");
                }
                Block::Epigraph(inner) => {
                    self.open("div", "epigraph");
                    self.blocks(inner, level);
                    self.close("div");
                }
                Block::Poem(poem) => {
                    self.open("div", "poem");
                    if !poem.title.is_empty() {
                        self.open("p", "subtitle");
                        self.lines(&poem.title);
                        self.close("p");
                    }
                    self.blocks(&poem.epigraphs, level);
                    for stanza in &poem.stanzas {
                        if self.is_cancelled() {
                            return;
                        }
                        if !stanza.title.is_empty() {
                            self.open("p", "subtitle");
                            self.lines(&stanza.title);
                            self.close("p");
                        }
                        for verse in &stanza.verses {
                            if self.is_cancelled() {
                                return;
                            }
                            self.open("p", "verse");
                            self.inlines(verse);
                            self.close("p");
                        }
                        self.terminal("stanza-sep");
                    }
                    for author in &poem.text_authors {
                        if self.is_cancelled() {
                            return;
                        }
                        self.open("p", "text-author");
                        self.inlines(author);
                        self.close("p");
                    }
                    self.close("div");
                }
                Block::Image { href } => self.image(href, "block-img"),
                Block::Cover { href } => self.image(href, "block-img book-cover"),
                Block::Styled { key, inner } => {
                    // Keep author tag/class/id coordinates unchanged for the cascade.
                    self.start(&key.tag, &key.classes, &key.id);
                    if !key.classes.is_empty() {
                        self.attr("class", &key.classes);
                    }
                    if !key.id.is_empty() {
                        self.attr("id", &key.id);
                    }
                    self.out.push('>');
                    match &**inner {
                        Block::Paragraph(line) | Block::Subtitle(line) => self.inlines(line),
                        Block::Cite(children) => self.blocks(children, level),
                        other => self.blocks(std::slice::from_ref(other), level),
                    }
                    self.close(&key.tag);
                }
                Block::Table(table) => self.table(table),
            }
        }
    }

    fn cite_blocks(&mut self, items: &[Block], level: u8) {
        for block in items {
            if self.is_cancelled() {
                return;
            }
            match block {
                Block::Paragraph(line) => {
                    self.open("p", "in-cite");
                    self.inlines(line);
                    self.close("p");
                }
                Block::Subtitle(line) => {
                    self.open("p", "subtitle in-cite");
                    self.inlines(line);
                    self.close("p");
                }
                Block::Cite(inner) => self.cite_blocks(inner, level),
                other => self.blocks(std::slice::from_ref(other), level),
            }
        }
    }

    fn section(&mut self, section: &Section, level: u8, extra_class: Option<&str>) {
        let id = section.id.as_deref().unwrap_or("");
        let cover = cover_section(section);
        let mut class = extra_class.unwrap_or("").to_owned();
        if cover {
            if extra_class.is_some() {
                class.push(' ');
            }
            class.push_str("book-cover-frame");
        }
        self.start("section", &class, id);
        if !id.is_empty() {
            self.attr("id", id);
        }
        if extra_class.is_some() || cover {
            self.attr("class", &class);
        }
        self.out.push('>');
        if !section.title.is_empty() {
            let tag = format!("h{}", level.clamp(2, 6));
            self.open(&tag, "");
            self.lines(&section.title);
            self.close(&tag);
        }
        self.blocks(&section.epigraphs, level);
        self.blocks(&section.children, level.saturating_add(1));
        self.close("section");
    }

    fn table(&mut self, table: &Table) {
        self.open("table", "");
        for row in &table.rows {
            if self.is_cancelled() {
                return;
            }
            self.open("tr", "");
            for cell in &row.cells {
                if self.is_cancelled() {
                    return;
                }
                let tag = if cell.header { "th" } else { "td" };
                let align = cell.align.as_deref().map(|align| match align {
                    "right" => "right",
                    "center" => "center",
                    _ => "left",
                });
                self.start(tag, "", "");
                if let Some(index) = &mut self.index {
                    index.table_cell(cell.colspan, cell.rowspan, align);
                }
                if cell.colspan > 1 {
                    self.attr("colspan", &cell.colspan.to_string());
                }
                if cell.rowspan > 1 {
                    self.attr("rowspan", &cell.rowspan.to_string());
                }
                if let Some(align) = align {
                    self.attr("style", &format!("text-align:{align}"));
                }
                self.out.push('>');
                self.inlines(&cell.content);
                self.close(tag);
            }
            self.close("tr");
        }
        self.close("table");
    }

    fn notes(&mut self) {
        if self.doc.notes.is_empty() {
            return;
        }
        // The appendix heading is presentation, not searchable note source.
        self.out
            .push_str("<hr/><section class=\"notes\"><h2>Notes</h2>");
        for (i, note) in self.doc.notes.iter().enumerate() {
            if self.is_cancelled() {
                return;
            }
            if let Some(index) = &mut self.index {
                index.scope(Scope::Note(
                    u32::try_from(i).expect("Note ordinal exceeds u32"),
                ));
            }
            self.start("p", "note", &note.id);
            self.attr("class", "note");
            self.attr("id", &note.id);
            self.out.push('>');
            if !note.title.is_empty() {
                self.open("sup", "note-num");
                self.lines(&note.title);
                self.close("sup");
                self.text(" ");
            }
            // Preserve the existing flattened note paragraph and its separators.
            for (i, block) in note.content.iter().enumerate() {
                if self.is_cancelled() {
                    return;
                }
                if i > 0 {
                    self.text(" ");
                }
                if let Block::Paragraph(line) | Block::Subtitle(line) = block {
                    self.inlines(line);
                }
            }
            self.close("p");
        }
        self.out.push_str("</section>");
    }
}

fn cover_section(section: &Section) -> bool {
    section.title.is_empty()
        && section.epigraphs.is_empty()
        && match section.children.as_slice() {
            [Block::Cover { .. }] => true,
            [Block::Section(inner)] => cover_section(inner),
            _ => false,
        }
}

fn escape_attr(s: &str, out: &mut String) {
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '"' => out.push_str("&quot;"),
            '\r' => out.push_str("&#13;"),
            _ => out.push(ch),
        }
    }
}
