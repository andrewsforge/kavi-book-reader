//! FB2 parser → [`Document`].
//!
//! FB2 is a single XML file with a recursive section structure, so we use
//! recursive descent over the DOM (`roxmltree`) rather than a streaming stack.
//!
//! Tag names are taken by local name (without namespace), and `href` links also
//! by the local attribute name, since books contain both `l:href` and
//! `xlink:href`.

use std::collections::BTreeSet;

use base64::Engine;
use roxmltree::Node;

use crate::dom::{
    Author, Block, Document, Image, Inline, Line, LinkKind, Metadata, NoteSection, Poem, Section,
    Sequence, Stanza, Table, TableCell, TableRow, TocEntry,
};
use crate::encoding;

mod inlines;

use inlines::{append_inline_node, has_meaningful_inlines, parse_inlines};

#[derive(Default)]
pub(super) struct ParseStats {
    #[cfg(all(debug_assertions, feature = "trace_logs"))]
    pub(super) normalized_block_paragraphs: usize,
    #[cfg(all(debug_assertions, feature = "trace_logs"))]
    pub(super) line_breaks: usize,
}

#[cfg(all(debug_assertions, feature = "trace_logs"))]
impl ParseStats {
    pub(super) const fn record_normalized_block_paragraph(&mut self) {
        self.normalized_block_paragraphs += 1;
    }

    pub(super) const fn record_line_break(&mut self) {
        self.line_breaks += 1;
    }
}

/// Parse FB2 (raw bytes in any encoding) into the document model.
///
/// # Errors
///
/// Returns an error if the XML could not be parsed.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn parse(bytes: &[u8]) -> Result<Document, roxmltree::Error> {
    let (text, _enc) = encoding::decode(bytes);
    let xml = roxmltree::Document::parse(&text)?;
    let root = xml.root_element();

    let mut doc = Document::default();
    let mut stats = ParseStats::default();
    for child in elements(root) {
        match tag(child) {
            "description" => parse_description(child, &mut doc.meta, &mut stats),
            "body" => match attr(child, "name") {
                Some("notes" | "comments") => parse_notes(child, &mut doc.notes, &mut stats),
                _ => doc.body.extend(parse_blocks(child, &mut stats)),
            },
            "binary" => {
                if let Some((id, img)) = parse_binary(child) {
                    doc.images.insert(id, img);
                }
            }
            "stylesheet" => {
                if let Some(css) = text_of(child) {
                    doc.stylesheets.push((0, css));
                }
            }
            _ => {}
        }
    }
    build_toc(&mut doc);
    #[cfg(all(debug_assertions, feature = "trace_logs"))]
    tracing::trace!(
        normalized_block_paragraphs = stats.normalized_block_paragraphs,
        line_breaks = stats.line_breaks,
        "FB2 parse normalization completed"
    );
    Ok(doc)
}

/// Metadata from the file HEAD without a full parse — for a streaming scan of
/// network libraries (only the first chunk of the book is fetched, not the whole file).
///
/// FB2 keeps `<description>` (title, authors, series) at the start of the
/// document, before `<body>`; the cover, however, lives in `<binary>` at the
/// END of the file, so it does not reach the head and is not extracted here.
/// Returns `None` if `</description>` did not fit into the given chunk (the head
/// must be taken larger) or the XML is malformed.
#[must_use]
pub fn head_meta(head: &[u8]) -> Option<Metadata> {
    let (text, _enc) = encoding::decode(head);
    // Cut off at the end of the description and close the root — this yields a
    // valid mini-FB2 (the prolog and <FictionBook …> are already in the head), parseable by roxmltree.
    let end = text.find("</description>")? + "</description>".len();
    let mini = format!("{}</FictionBook>", &text[..end]);
    let xml = roxmltree::Document::parse(&mini).ok()?;
    let mut meta = Metadata::default();
    let mut stats = ParseStats::default();
    for child in elements(xml.root_element()) {
        if tag(child) == "description" {
            parse_description(child, &mut meta, &mut stats);
        }
    }
    Some(meta)
}

/// Build the FB2 table of contents from the document's section tree.
///
/// The function uses only `Block::Section`: poem titles and `Block::Subtitle`
/// do not enter the table of contents. Every section with a non-empty title is
/// guaranteed a unique `Section.id`, and `Document.toc` gets an entry with
/// `href = "#<id>"` and a level matching the section depth.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn build_toc(document: &mut Document) {
    let mut author_ids = BTreeSet::new();
    collect_author_section_ids(&document.body, &mut author_ids);

    let mut state = TocBuildState::new(author_ids);
    collect_toc_from_blocks(&mut document.body, 1, &mut state);
    document.toc = state.entries;

    #[cfg(all(debug_assertions, feature = "trace_logs"))]
    tracing::debug!(
        toc_entries = document.toc.len(),
        "FB2 table of contents built"
    );
}

struct TocBuildState {
    author_ids: BTreeSet<String>,
    used_ids: BTreeSet<String>,
    next_generated_id: usize,
    entries: Vec<TocEntry>,
}

impl TocBuildState {
    const fn new(author_ids: BTreeSet<String>) -> Self {
        Self {
            author_ids,
            used_ids: BTreeSet::new(),
            next_generated_id: 1,
            entries: Vec::new(),
        }
    }

    fn ensure_section_id(&mut self, section: &mut Section) -> String {
        let author_id = section.id.as_deref().filter(|id| !id.trim().is_empty());
        let id = match author_id {
            Some(id) if !self.used_ids.contains(id) => id.to_string(),
            Some(id) => self.unique_id(id),
            None => self.generated_id(),
        };

        self.used_ids.insert(id.clone());
        section.id = Some(id.clone());
        id
    }

    fn generated_id(&mut self) -> String {
        loop {
            let candidate = format!("sec-{}", self.next_generated_id);
            self.next_generated_id += 1;
            if self.is_generated_id_available(&candidate) {
                return candidate;
            }
        }
    }

    fn unique_id(&self, base: &str) -> String {
        let mut suffix = 1usize;
        loop {
            let candidate = format!("{base}-{suffix}");
            if !self.used_ids.contains(&candidate) && !self.author_ids.contains(&candidate) {
                return candidate;
            }
            suffix += 1;
        }
    }

    fn is_generated_id_available(&self, candidate: &str) -> bool {
        !self.used_ids.contains(candidate) && !self.author_ids.contains(candidate)
    }
}

fn collect_author_section_ids(blocks: &[Block], out: &mut BTreeSet<String>) {
    for block in blocks {
        if let Block::Section(section) = block {
            if let Some(id) = section.id.as_deref().filter(|id| !id.trim().is_empty()) {
                out.insert(id.to_string());
            }
            collect_author_section_ids(&section.children, out);
        }
    }
}

fn collect_toc_from_blocks(blocks: &mut [Block], level: u8, state: &mut TocBuildState) {
    for block in blocks {
        if let Block::Section(section) = block {
            collect_toc_from_section(section, level, state);
        }
    }
}

fn collect_toc_from_section(section: &mut Section, level: u8, state: &mut TocBuildState) {
    let title = section_title(&section.title);
    if !title.is_empty() {
        let id = state.ensure_section_id(section);
        state.entries.push(TocEntry {
            title,
            href: format!("#{id}"),
            level,
        });
    }

    collect_toc_from_blocks(&mut section.children, level.saturating_add(1), state);
}

fn section_title(lines: &[Line]) -> String {
    let mut words = Vec::new();
    for line in lines {
        collect_inline_text(line, &mut words);
    }
    words.join(" ")
}

fn collect_inline_text(items: &[Inline], words: &mut Vec<String>) {
    for item in items {
        match item {
            Inline::Text(text) => words.extend(text.split_whitespace().map(str::to_string)),
            Inline::Emphasis(content)
            | Inline::Strong(content)
            | Inline::Strikethrough(content)
            | Inline::Underline(content)
            | Inline::Subscript(content)
            | Inline::Superscript(content)
            | Inline::Code(content)
            | Inline::Styled { content, .. }
            | Inline::Link {
                kind: LinkKind::Internal | LinkKind::External,
                content,
                ..
            } => collect_inline_text(content, words),
            Inline::Image { .. }
            | Inline::LineBreak
            | Inline::Link {
                kind: LinkKind::Note,
                ..
            } => {}
        }
    }
}

// ───────────────────────────── metadata ─────────────────────────────

fn parse_description(node: Node, meta: &mut Metadata, stats: &mut ParseStats) {
    for child in elements(node) {
        match tag(child) {
            "title-info" => parse_title_info(child, meta, stats),
            "publish-info" => {
                for c in elements(child) {
                    if tag(c) == "year" {
                        meta.year = text_of(c);
                    }
                }
            }
            _ => {}
        }
    }
}

fn parse_title_info(node: Node, meta: &mut Metadata, stats: &mut ParseStats) {
    for c in elements(node) {
        match tag(c) {
            "genre" => {
                if let Some(g) = text_of(c) {
                    meta.genres.push(g);
                }
            }
            "author" => meta.authors.push(parse_author(c)),
            "book-title" => meta.title = text_of(c),
            "lang" => meta.lang = text_of(c),
            "annotation" => meta.annotation = parse_blocks(c, stats),
            // Take the FIRST sequence — it is the author series; later ones are
            // usually publisher series ("Fantastic Action" etc.), not needed for the volume.
            "sequence" if meta.sequence.is_none() => {
                meta.sequence = Some(Sequence {
                    name: attr(c, "name").unwrap_or_default().to_string(),
                    number: attr(c, "number").and_then(|s| s.parse().ok()),
                });
            }
            "coverpage" => {
                for ic in elements(c) {
                    if tag(ic) == "image" {
                        meta.cover_href = href(ic);
                    }
                }
            }
            _ => {}
        }
    }
}

fn parse_author(node: Node) -> Author {
    let mut a = Author::default();
    for c in elements(node) {
        match tag(c) {
            "first-name" => a.first_name = text_of(c),
            "middle-name" => a.middle_name = text_of(c),
            "last-name" => a.last_name = text_of(c),
            "nickname" => a.nickname = text_of(c),
            _ => {}
        }
    }
    a
}

// ─────────────────────────────── blocks ─────────────────────────────────

fn parse_blocks(node: Node, stats: &mut ParseStats) -> Vec<Block> {
    let mut blocks = Vec::new();
    for c in elements(node) {
        match tag(c) {
            "section" => blocks.push(Block::Section(parse_section(c, stats))),
            "p" => blocks.extend(parse_paragraph_blocks(c, stats)),
            "text-author" => blocks.push(Block::Paragraph(parse_inlines(c, stats))),
            "subtitle" => blocks.push(Block::Subtitle(parse_inlines(c, stats))),
            "empty-line" => blocks.push(Block::EmptyLine),
            "cite" => blocks.push(Block::Cite(parse_blocks(c, stats))),
            "epigraph" => blocks.push(Block::Epigraph(parse_blocks(c, stats))),
            "poem" => blocks.push(Block::Poem(parse_poem(c, stats))),
            "image" => {
                if let Some(h) = href(c) {
                    blocks.push(Block::Image { href: h });
                }
            }
            "table" => blocks.push(Block::Table(parse_table(c, stats))),
            _ => {}
        }
    }
    blocks
}

fn parse_section(node: Node, stats: &mut ParseStats) -> Section {
    let mut s = Section {
        id: attr(node, "id").map(str::to_string),
        ..Default::default()
    };
    for c in elements(node) {
        match tag(c) {
            "title" => s.title = parse_lines(c, stats),
            "epigraph" => s.epigraphs.push(Block::Epigraph(parse_blocks(c, stats))),
            "section" => s.children.push(Block::Section(parse_section(c, stats))),
            "p" => s.children.extend(parse_paragraph_blocks(c, stats)),
            "subtitle" => s.children.push(Block::Subtitle(parse_inlines(c, stats))),
            "empty-line" => s.children.push(Block::EmptyLine),
            "cite" => s.children.push(Block::Cite(parse_blocks(c, stats))),
            "poem" => s.children.push(Block::Poem(parse_poem(c, stats))),
            "image" => {
                if let Some(h) = href(c) {
                    s.children.push(Block::Image { href: h });
                }
            }
            "table" => s.children.push(Block::Table(parse_table(c, stats))),
            _ => {}
        }
    }
    s
}

fn parse_poem(node: Node, stats: &mut ParseStats) -> Poem {
    let mut poem = Poem::default();
    for c in elements(node) {
        match tag(c) {
            "title" => poem.title = parse_lines(c, stats),
            "epigraph" => poem.epigraphs.push(Block::Epigraph(parse_blocks(c, stats))),
            "text-author" => poem.text_authors.push(parse_inlines(c, stats)),
            "stanza" => {
                let mut st = Stanza::default();
                for v in elements(c) {
                    match tag(v) {
                        "title" => st.title = parse_lines(v, stats),
                        "v" => st.verses.push(parse_inlines(v, stats)),
                        _ => {}
                    }
                }
                poem.stanzas.push(st);
            }
            _ => {}
        }
    }
    poem
}

fn parse_table(node: Node, stats: &mut ParseStats) -> Table {
    let mut table = Table::default();
    for tr in elements(node).filter(|n| tag(*n) == "tr") {
        let mut row = TableRow::default();
        for cell in elements(tr) {
            let header = match tag(cell) {
                "th" => true,
                "td" => false,
                _ => continue,
            };
            row.cells.push(TableCell {
                header,
                colspan: attr(cell, "colspan")
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(1),
                rowspan: attr(cell, "rowspan")
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(1),
                align: attr(cell, "align").map(str::to_string),
                content: parse_inlines(cell, stats),
            });
        }
        table.rows.push(row);
    }
    table
}

/// Lines inside `<title>`/`<stanza>`: each `<p>` (or `<empty-line/>`) is a line.
fn parse_lines(node: Node, stats: &mut ParseStats) -> Vec<Line> {
    let mut lines = Vec::new();
    for c in elements(node) {
        match tag(c) {
            "p" => lines.push(parse_inlines(c, stats)),
            "empty-line" => lines.push(Vec::new()),
            _ => {}
        }
    }
    lines
}

fn parse_notes(node: Node, notes: &mut Vec<NoteSection>, stats: &mut ParseStats) {
    for sec in elements(node).filter(|n| tag(*n) == "section") {
        let Some(id) = attr(sec, "id") else { continue };
        let mut ns = NoteSection {
            id: id.to_string(),
            ..Default::default()
        };
        for c in elements(sec) {
            match tag(c) {
                "title" => ns.title = parse_lines(c, stats),
                "p" => ns.content.extend(parse_paragraph_blocks(c, stats)),
                "empty-line" => ns.content.push(Block::EmptyLine),
                _ => {}
            }
        }
        notes.push(ns);
    }
}

fn parse_paragraph_blocks(node: Node, stats: &mut ParseStats) -> Vec<Block> {
    let mut blocks = Vec::new();
    let mut pending = Vec::new();
    let mut found_block_child = false;
    for child in node.children() {
        if child.is_text() {
            if let Some(text) = child.text() {
                pending.push(Inline::Text(text.to_string()));
            }
        } else if child.is_element() && is_paragraph_block_child(child) {
            if !found_block_child {
                #[cfg(all(debug_assertions, feature = "trace_logs"))]
                stats.record_normalized_block_paragraph();
                found_block_child = true;
            }
            push_pending_paragraph(&mut blocks, &mut pending);
            push_paragraph_block_child(&mut blocks, child, stats);
        } else if child.is_element() {
            append_inline_node(&mut pending, child, stats);
        }
    }
    if !found_block_child {
        return vec![Block::Paragraph(pending)];
    }
    push_pending_paragraph(&mut blocks, &mut pending);
    blocks
}

fn push_paragraph_block_child(blocks: &mut Vec<Block>, node: Node, stats: &mut ParseStats) {
    match tag(node) {
        "section" => blocks.push(Block::Section(parse_section(node, stats))),
        "p" => blocks.extend(parse_paragraph_blocks(node, stats)),
        "subtitle" => blocks.push(Block::Subtitle(parse_inlines(node, stats))),
        "empty-line" => blocks.push(Block::EmptyLine),
        "cite" => blocks.push(Block::Cite(parse_blocks(node, stats))),
        "epigraph" => blocks.push(Block::Epigraph(parse_blocks(node, stats))),
        "poem" => blocks.push(Block::Poem(parse_poem(node, stats))),
        "table" => blocks.push(Block::Table(parse_table(node, stats))),
        _ => {}
    }
}

fn is_paragraph_block_child(node: Node) -> bool {
    matches!(
        tag(node),
        "p" | "subtitle" | "empty-line" | "cite" | "epigraph" | "poem" | "table" | "section"
    )
}

fn push_pending_paragraph(blocks: &mut Vec<Block>, pending: &mut Vec<Inline>) {
    if has_meaningful_inlines(pending) {
        blocks.push(Block::Paragraph(std::mem::take(pending)));
    } else {
        pending.clear();
    }
}

/// Extract an embedded `<binary id="…">` image from an ARBITRARY chunk of FB2
/// (e.g. the file's tail) via a text search, without a full XML parse.
///
/// For the 3rd pass of a streaming scan of network libraries: the cover lives
/// in `<binary>` at the end of the document, and there is no need to fetch the
/// whole book for it — reading the tail is enough. `None` if a `<binary>` with
/// that `id` did not fall into the given chunk (the tail must be taken larger)
/// or the base64 does not decode.
#[must_use]
pub fn binary_by_id(chunk: &[u8], id: &str) -> Option<Image> {
    let text = String::from_utf8_lossy(chunk);
    let needle = format!("id=\"{id}\"");
    let mut from = 0;
    loop {
        let open = text[from..].find("<binary")? + from;
        let gt = text[open..].find('>')? + open;
        let tag = &text[open..gt];
        if tag.contains(&needle) {
            let media_type = tag
                .split_once("content-type=\"")
                .and_then(|(_, r)| r.split_once('"').map(|(m, _)| m.to_owned()))
                .unwrap_or_else(|| "application/octet-stream".to_owned());
            let close = text[gt + 1..].find("</binary>")? + gt + 1;
            let raw: String = text[gt + 1..close].split_whitespace().collect();
            let data = base64::engine::general_purpose::STANDARD.decode(raw).ok()?;
            return Some(Image { media_type, data });
        }
        from = gt + 1;
    }
}

fn parse_binary(node: Node) -> Option<(String, Image)> {
    let id = attr(node, "id")?.to_string();
    let media_type = attr(node, "content-type")
        .unwrap_or("application/octet-stream")
        .to_string();
    // base64 in FB2 is usually split across lines — strip spaces/newlines.
    let raw: String = node.text().unwrap_or_default().split_whitespace().collect();
    let data = base64::engine::general_purpose::STANDARD.decode(raw).ok()?;
    Some((id, Image { media_type, data }))
}

/// Local name of an element (without the namespace prefix).
fn tag<'a>(node: Node<'a, 'a>) -> &'a str {
    node.tag_name().name()
}

/// Attribute value by local name (catches both `l:href` and `xlink:href`).
fn attr<'a>(node: Node<'a, 'a>, name: &str) -> Option<&'a str> {
    node.attributes()
        .find(|a| a.name() == name)
        .map(|a| a.value())
}

/// `href` link (any namespace), as an owned string.
fn href(node: Node) -> Option<String> {
    attr(node, "href").map(str::to_string)
}

/// Child elements (without text/service nodes).
fn elements<'a, 'i>(node: Node<'a, 'i>) -> impl Iterator<Item = Node<'a, 'i>> {
    node.children().filter(Node::is_element)
}

/// Collect the flat text of an element (for simple fields like name/title).
fn text_of(node: Node) -> Option<String> {
    let s: String = node
        .descendants()
        .filter(Node::is_text)
        .filter_map(|d| d.text())
        .collect::<String>()
        .trim()
        .to_string();
    (!s.is_empty()).then_some(s)
}
