//! Composition of one ready page from Rust-selected fragments.

use super::{MapEntry, Piece, ReadyPage};
use crate::html::subtree::{Resources, Writer};
use crate::html::units::UnitEmitter;
use crate::html::IndexedHtml;
use crate::linebreak::cursor::text::Entry;
use crate::linebreak::line::Line;
use crate::linebreak::notes::Occurrence;
use crate::linebreak::table_grid::Grid;
use crate::linebreak::TableGeometry;
use crate::paginate::Page;
use crate::source::text::units::UnitKind;

/// Finalized lines `[from, to)` of one paragraph, with all of its lines and
/// source units so paragraph edges and seams are known.
pub struct Lines<'a> {
    /// Semantic paragraph element owning the lines.
    pub element: usize,
    /// Every line of the paragraph.
    pub lines: &'a [Line],
    /// The paragraph's units; objects are written by the composer.
    pub entries: &'a [Entry],
    /// First selected line.
    pub from: usize,
    /// Line past the last selected one.
    pub to: usize,
}

/// A Rust-selected source range of a measured table.
pub struct TablePart<'a> {
    /// Native occupancy from the source.
    pub grid: &'a Grid,
    /// Measured grid and legal parts.
    pub geometry: &'a TableGeometry,
    /// First atom of the selected parts.
    pub start: u32,
    /// Atom past the selected parts.
    pub end: u32,
    /// Whether this fragment presents the repeated header.
    pub repeat: bool,
}

/// One body item in flow order.
pub enum Body<'a> {
    /// Lines of one paragraph.
    Lines(Lines<'a>),
    /// A block image or cover, by its indexed element.
    Object(usize),
    /// A fixed-height terminal block, by its indexed element.
    Leaf(usize),
    /// Selected parts of one table.
    Table(TablePart<'a>),
}

/// One footer fragment of a note presentation.
pub struct Footer<'a> {
    /// Source note ordinal.
    pub note: u32,
    /// Presentation occurrence carried through continuations.
    pub occurrence: Occurrence,
    /// The selected note lines.
    pub lines: Lines<'a>,
}

/// Composes ready pages from one source, its effective styles and resources.
pub struct Composer<'e, 's, 'c, 'r> {
    emitter: &'e mut UnitEmitter<'s, 'c>,
    writer: Writer<'r>,
}

const ZERO_BOX: &str = "margin:0!important;padding:0!important;border-width:0!important;";
const OPEN_TOP: &str =
    "margin-top:0!important;padding-top:0!important;border-top-width:0!important;";
const OPEN_BOTTOM: &str =
    "margin-bottom:0!important;padding-bottom:0!important;border-bottom-width:0!important;";

impl<'e, 's, 'c, 'r> Composer<'e, 's, 'c, 'r> {
    /// Use the emitter that produced the measured units of this layout revision.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn new(
        emitter: &'e mut UnitEmitter<'s, 'c>,
        source: &'r IndexedHtml,
        resources: &'r Resources<'r>,
    ) -> Self {
        Self {
            emitter,
            writer: Writer::new(source, resources),
        }
    }

    /// Compose one finalized page from its selected body items and footer fragments.
    ///
    /// # Errors
    /// Rejects missing measurements, lines without a measured baseline, unknown
    /// elements and table parts outside their table.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn page(
        &mut self,
        page: &Page,
        body: &[Body<'_>],
        footer: &[Footer<'_>],
    ) -> Result<ReadyPage, &'static str> {
        let mut content = String::new();
        let mut map = Vec::new();
        let mut local = 0;
        let mut pieces = Vec::new();
        let mut start = 0;
        while start < body.len() {
            let text = body[start..]
                .iter()
                .take_while(|item| matches!(item, Body::Lines(_)))
                .count();
            if text > 0 {
                let items: Vec<&Lines<'_>> = body[start..start + text]
                    .iter()
                    .filter_map(|item| match item {
                        Body::Lines(lines) => Some(lines),
                        _ => None,
                    })
                    .collect();
                self.text(&items, false, &mut content, &mut pieces)?;
                start += text;
                continue;
            }
            self.block(&body[start], &mut content, &mut pieces)?;
            start += 1;
        }
        extend(&mut map, &mut local, pieces, None);
        let mut foot = String::new();
        for fragment in footer {
            let mut pieces = Vec::new();
            self.text(&[&fragment.lines], true, &mut foot, &mut pieces)?;
            extend(
                &mut map,
                &mut local,
                pieces,
                Some((fragment.note, fragment.occurrence.0)),
            );
        }
        #[cfg(all(debug_assertions, feature = "trace_logs"))]
        tracing::trace!(
            page = page.index,
            body = body.len(),
            notes = footer.len(),
            html_bytes = content.len() + foot.len(),
            map = map.len(),
            "Ready page composed"
        );
        Ok(ReadyPage {
            index: page.index,
            content,
            foot,
            map,
            anchor: super::anchor(self.writer.index, page),
        })
    }

    /// Objects, terminals and tables keep their semantic markup and the
    /// authored-style scope of their block, as measured.
    fn block(
        &self,
        item: &Body<'_>,
        out: &mut String,
        pieces: &mut Vec<Piece>,
    ) -> Result<(), &'static str> {
        let element = match item {
            Body::Object(element) | Body::Leaf(element) => *element,
            Body::Table(part) => part.grid.element,
            Body::Lines(_) => return Err("Text lines are composed with their paragraph context"),
        };
        let range = self
            .writer
            .index
            .element_range(element)
            .ok_or("Unknown page element")?;
        let root = self
            .writer
            .block_root(range.start.scope, range.start.block)?;
        let scope = self.writer.fragment_scope(root);
        if let Some(scope) = scope {
            out.push_str("<div class=\"");
            out.push_str(scope);
            out.push_str("\" style=\"display:contents\">");
        }
        match item {
            Body::Table(part) => crate::html::table::write(&self.writer, root, part, out, pieces)?,
            _ => self.writer.subtree(element, None, true, out, pieces)?,
        }
        if scope.is_some() {
            out.push_str("</div>");
        }
        Ok(())
    }

    /// Consecutive paragraphs share their common semantic context. Shells above
    /// the block root carry no box; box edges inside it are kept only where the
    /// page shows the element's first or last line, as allocation charged them.
    fn text(
        &mut self,
        items: &[&Lines<'_>],
        note: bool,
        out: &mut String,
        pieces: &mut Vec<Piece>,
    ) -> Result<(), &'static str> {
        let index = self.writer.index;
        let chains: Vec<Vec<usize>> = items
            .iter()
            .map(|item| self.emitter.context_path(item.element))
            .collect();
        let mut open: Vec<usize> = Vec::new();
        for (i, item) in items.iter().enumerate() {
            let chain = &chains[i];
            let first = item.lines.get(item.from).ok_or("Empty line selection")?;
            let root = self
                .writer
                .block_root(first.source.start.scope, first.source.start.block)?;
            let root_depth = chain
                .iter()
                .position(|node| *node == root)
                .ok_or("Paragraph outside its block")?;
            let common = open.iter().zip(chain).take_while(|(a, b)| a == b).count();
            for node in open.drain(common..).rev() {
                self.writer.close(node, out);
            }
            for (depth, &node) in chain.iter().enumerate().skip(common) {
                let last = (i..items.len())
                    .take_while(|&k| chains[k].get(..=depth) == chain.get(..=depth))
                    .last()
                    .unwrap_or(i);
                let mut shell = self.emitter.context_shell(node, note)?;
                let mut extra = String::new();
                if depth < root_depth {
                    extra.push_str(ZERO_BOX);
                } else {
                    if !edge(index, items[i], node, true)? {
                        extra.push_str(OPEN_TOP);
                    }
                    if !edge(index, items[last], node, false)? {
                        extra.push_str(OPEN_BOTTOM);
                    }
                }
                if !extra.is_empty() {
                    shell.truncate(shell.len().saturating_sub(2));
                    shell.push_str(&extra);
                    shell.push_str("\">");
                }
                out.push_str(&shell);
                open.push(node);
            }
            let text = index.text.as_str();
            for line in item
                .lines
                .get(item.from..item.to)
                .ok_or("Invalid line selection")?
            {
                let emitter = &mut *self.emitter;
                let writer = &self.writer;
                crate::html::line::write(
                    line,
                    item.entries,
                    text,
                    &mut |entry, out, pieces| {
                        let object = terminal(writer, entry)?;
                        let (before, after) = emitter.object_shells(&entry.unit, object)?;
                        out.push_str(&before);
                        writer.subtree(object, None, true, out, pieces)?;
                        out.push_str(&after);
                        Ok(())
                    },
                    out,
                    pieces,
                )?;
            }
        }
        for node in open.into_iter().rev() {
            self.writer.close(node, out);
        }
        Ok(())
    }
}

/// Whether the page shows `node`'s top (or bottom) box edge for this item: the
/// paragraph's first (last) line, and for a container also its first (last) text.
fn edge(
    index: &crate::source::SourceIndex,
    item: &Lines<'_>,
    node: usize,
    top: bool,
) -> Result<bool, &'static str> {
    let shown = if top {
        item.from == 0
    } else {
        item.to == item.lines.len()
    };
    if node == item.element || !shown {
        return Ok(shown);
    }
    let container = index.element_range(node).ok_or("Unknown container")?;
    let paragraph = index
        .element_range(item.element)
        .ok_or("Unknown paragraph")?;
    Ok(if top {
        container.start == paragraph.start
    } else {
        container.end == paragraph.end
    })
}

/// The atomic element presenting an object unit: an image, an image-bearing
/// marker or an empty terminal whose range equals the unit's coverage.
fn terminal(writer: &Writer<'_>, entry: &Entry) -> Result<usize, &'static str> {
    if entry.unit.kind != UnitKind::Object {
        return Err("Not an object unit");
    }
    let index = writer.index;
    let end = index.subtree_end(entry.unit.element);
    (entry.unit.element + 1..end)
        .find(|&node| {
            let element = &index.elements[node];
            (element.tag == "img"
                || element
                    .classes
                    .split_ascii_whitespace()
                    .any(|class| class == "note-ref")
                || index.subtree_end(node) == node + 1)
                && index.element_range(node) == Some(entry.unit.source)
        })
        .ok_or("Object unit has no terminal element")
}

/// Assign cumulative local offsets to pieces written in `textContent` order.
fn extend(
    map: &mut Vec<MapEntry>,
    local: &mut u32,
    pieces: Vec<Piece>,
    note: Option<(u32, usize)>,
) {
    for piece in pieces {
        let start = *local;
        *local = local.saturating_add(piece.units);
        map.push(MapEntry {
            source: piece.source,
            local: (start, *local),
            kind: piece.kind,
            note,
        });
    }
}
