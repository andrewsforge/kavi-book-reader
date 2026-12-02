//! Original semantic element subtrees written back from the source index.
//!
//! Measurement hosts and ready table parts need individual elements, not the
//! whole book. The index built by the semantic visitor retains every element,
//! text run, link, image and cell span in visitor order, so one element can be
//! written with its original node ordinal, attributes, resource URL and text,
//! escaped exactly as the visitor escapes it. Child order follows the builder's
//! `childNodes` slots, so no document traversal or second parser is involved.

use super::page::{Kind, Piece};
use super::{escape_attr, inline::escape_text};
use crate::source::{Scope, SourceIndex, SourceRange};
use std::fmt::Write as _;

/// Source-owned resources resolved at emission time.
pub struct Resources<'a> {
    /// Owned resource URL of an original image link.
    pub url: &'a dyn Fn(&str) -> Option<String>,
    /// Fitted image content box `[width, height]` by indexed element.
    pub fit: &'a dyn Fn(usize) -> Option<[f32; 2]>,
}

/// Writes elements of one indexed source.
pub(crate) struct Writer<'a> {
    pub index: &'a SourceIndex,
    style_ids: &'a [(usize, String)],
    resources: &'a Resources<'a>,
}

struct Open {
    node: usize,
    children: u32,
    marker: bool,
}

/// Presentation options of one written element shell.
#[derive(Clone, Copy)]
pub(crate) struct Shell<'s> {
    /// Keep the authored-style ID; repeated decoration must not duplicate it.
    pub ids: bool,
    /// Declarations appended to the element's own style.
    pub style: &'s str,
    /// Pre-escaped attributes appended to the original ones.
    pub attrs: &'s str,
    /// Replacement row span of a cell clipped to a row band.
    pub rowspan: Option<usize>,
}

impl<'s> Shell<'s> {
    /// Original attributes only.
    pub const fn ids(ids: bool) -> Self {
        Self {
            ids,
            style: "",
            attrs: "",
            rowspan: None,
        }
    }

    /// Original attributes with appended declarations.
    pub const fn style(style: &'s str) -> Self {
        Self {
            ids: true,
            style,
            attrs: "",
            rowspan: None,
        }
    }
}

impl<'a> Writer<'a> {
    pub fn new(source: &'a super::IndexedHtml, resources: &'a Resources<'a>) -> Self {
        Self {
            index: &source.index,
            style_ids: &source.style_ids,
            resources,
        }
    }

    fn style_id(&self, node: usize) -> Option<&'a str> {
        let ids = self.style_ids;
        ids.binary_search_by_key(&node, |(node, _)| *node)
            .ok()
            .map(|index| ids[index].1.as_str())
    }

    /// Whether the element is written without content or closing tag.
    pub fn void(&self, node: usize) -> bool {
        matches!(self.index.elements[node].tag.as_str(), "br" | "img")
    }

    /// Open one element with its original attributes, node ordinal and fitted
    /// image size, adjusted by `shell`.
    pub fn open(&self, node: usize, shell: Shell<'_>, out: &mut String) {
        let element = &self.index.elements[node];
        out.push('<');
        out.push_str(&element.tag);
        out.push_str(" data-kavi-node=\"");
        out.push_str(&node.to_string());
        out.push('"');
        if !element.classes.is_empty() {
            out.push_str(" class=\"");
            escape_attr(&element.classes, out);
            out.push('"');
        }
        if let Some(id) = self.style_id(node).filter(|_| shell.ids) {
            out.push_str(" id=\"");
            escape_attr(id, out);
            out.push('"');
        }
        let links = &self.index.links;
        if let Ok(link) = links.binary_search_by_key(&node, |link| link.element) {
            out.push_str(" href=\"");
            escape_attr(&links[link].href, out);
            out.push('"');
        }
        let mut css = String::new();
        let cells = &self.index.table_cells;
        if let Ok(cell) = cells.binary_search_by_key(&node, |cell| cell.element) {
            let cell = &cells[cell];
            if cell.colspan > 1 {
                let _ = write!(out, " colspan=\"{}\"", cell.colspan);
            }
            match shell.rowspan {
                Some(span) => {
                    let _ = write!(out, " rowspan=\"{span}\"");
                }
                None if cell.rowspan > 1 => {
                    let _ = write!(out, " rowspan=\"{}\"", cell.rowspan);
                }
                None => {}
            }
            if let Some(align) = cell.align {
                css.push_str("text-align:");
                css.push_str(align);
                css.push(';');
            }
        }
        if element.tag == "img" {
            let images = &self.index.images;
            if let Ok(image) = images.binary_search_by_key(&node, |image| image.element) {
                if let Some(url) = (self.resources.url)(&images[image].href) {
                    out.push_str(" src=\"");
                    escape_attr(&url, out);
                    out.push('"');
                }
            }
            if let Some([width, height]) = (self.resources.fit)(node) {
                let _ = write!(
                    css,
                    "width:{width}px!important;height:{height}px!important;min-width:0!important;\
min-height:0!important;max-width:none!important;max-height:none!important;\
object-fit:contain!important;box-sizing:content-box!important;"
                );
            }
            out.push_str(" alt=\"\"");
        }
        out.push_str(shell.attrs);
        css.push_str(shell.style);
        if !css.is_empty() {
            out.push_str(" style=\"");
            escape_attr(&css, out);
            out.push('"');
        }
        out.push_str(if self.void(node) { "/>" } else { ">" });
    }

    /// Close an element opened by [`Self::open`]; void elements have no end tag.
    pub fn close(&self, node: usize, out: &mut String) {
        if !self.void(node) {
            out.push_str("</");
            out.push_str(&self.index.elements[node].tag);
            out.push('>');
        }
    }

    /// Ancestors from `top` (inclusive) down to the parent of `node`.
    pub fn path(&self, top: usize, node: usize) -> Result<Vec<usize>, &'static str> {
        let mut path = Vec::new();
        let mut current = self
            .index
            .elements
            .get(node)
            .ok_or("Unknown element")?
            .parent;
        while let Some(parent) = current {
            path.push(parent);
            if parent == top {
                path.reverse();
                return Ok(path);
            }
            current = self.index.elements[parent].parent;
        }
        if node == top {
            return Ok(Vec::new());
        }
        Err("Element lies outside its host")
    }

    /// Write `root` and its descendants. With `clip`, only atoms `[from, to)` of
    /// the root's block are written: intersecting elements keep their shells,
    /// text is cut at the clip's atom boundaries, and other children are
    /// omitted, as in the existing table-cell slice. Every text run, object and
    /// explicit break appends one source-map piece in `textContent` order.
    pub fn subtree(
        &self,
        root: usize,
        clip: Option<(u32, u32)>,
        ids: bool,
        out: &mut String,
        pieces: &mut Vec<Piece>,
    ) -> Result<(), &'static str> {
        self.subtree_with(root, clip, Shell::ids(ids), out, pieces)
    }

    /// [`Self::subtree`] with explicit options for the root shell; descendants
    /// keep their original attributes and the root's ID policy.
    pub fn subtree_with(
        &self,
        root: usize,
        clip: Option<(u32, u32)>,
        shell: Shell<'_>,
        out: &mut String,
        pieces: &mut Vec<Piece>,
    ) -> Result<(), &'static str> {
        let ids = shell.ids;
        let index = self.index;
        let range = index.element_range(root).ok_or("Missing element range")?;
        let block = index
            .block_index(range.start.scope, range.start.block)
            .ok_or("Element outside a source block")?;
        let atoms = index.atoms(block).ok_or("Missing block atoms")?;
        let atom_text = |atom: u32| {
            atoms
                .get(atom as usize)
                .map_or(index.blocks[block].text.end, |atom| atom.text.start)
        };
        let full = index
            .text_offset(range.start)
            .zip(index.text_offset(range.end))
            .map(|(start, end)| start..end)
            .ok_or("Missing element text range")?;
        // Runs are consumed from the element's own start so every childNodes slot
        // is visited; only the clipped text is written.
        let text = clip.map_or_else(|| full.clone(), |(from, to)| atom_text(from)..atom_text(to));
        let inside = |node: usize| -> Result<bool, &'static str> {
            let Some((from, to)) = clip else {
                return Ok(true);
            };
            let range = index.element_range(node).ok_or("Missing element range")?;
            Ok(range.start.atom < to && range.end.atom > from)
        };
        let end = index.subtree_end(root);
        let mut run = index.runs.partition_point(|run| run.text.end <= full.start);
        let marker = |node: usize| {
            index.elements[node]
                .classes
                .split_ascii_whitespace()
                .any(|class| class == "note-ref")
        };
        self.open(root, shell, out);
        self.object(root, pieces)?;
        let mut stack = vec![Open {
            node: root,
            children: 0,
            marker: marker(root),
        }];
        let mut next = root + 1;
        while let Some(top) = stack.last_mut() {
            if let Some(current) = index
                .runs
                .get(run)
                .filter(|current| current.parent == top.node && current.child == top.children)
            {
                top.children += 1;
                run += 1;
                let left = current.text.start.max(text.start);
                let right = current.text.end.min(text.end);
                if left < right {
                    let piece = &index.text[left..right];
                    escape_text(piece, out);
                    pieces.push(Piece {
                        source: SourceRange {
                            start: index
                                .text_address(block, left, false)
                                .ok_or("Invalid text start")?,
                            end: index
                                .text_address(block, right, true)
                                .ok_or("Invalid text end")?,
                        },
                        units: utf16(piece),
                        kind: if top.marker { Kind::Marker } else { Kind::Text },
                    });
                }
                continue;
            }
            if next < end && index.elements[next].parent == Some(top.node) {
                top.children += 1;
                let child = next;
                if inside(child)? {
                    let inherited = top.marker || marker(child);
                    self.open(child, Shell::ids(ids), out);
                    self.object(child, pieces)?;
                    stack.push(Open {
                        node: child,
                        children: 0,
                        marker: inherited,
                    });
                    next += 1;
                } else {
                    next = index.subtree_end(child);
                    while index
                        .runs
                        .get(run)
                        .is_some_and(|current| (child..next).contains(&current.parent))
                    {
                        run += 1;
                    }
                }
                continue;
            }
            let node = top.node;
            self.close(node, out);
            stack.pop();
        }
        Ok(())
    }

    /// Record an image or explicit break as an empty mapped object.
    fn object(&self, node: usize, pieces: &mut Vec<Piece>) -> Result<(), &'static str> {
        let kind = match self.index.elements[node].tag.as_str() {
            "img" => Kind::Object,
            "br" => Kind::Break,
            _ => return Ok(()),
        };
        pieces.push(Piece {
            source: self
                .index
                .element_range(node)
                .ok_or("Missing object range")?,
            units: 0,
            kind,
        });
        Ok(())
    }

    /// Classes of the nearest ancestor carrying an authored `frag-N` scope.
    pub fn fragment_scope(&self, node: usize) -> Option<&'a str> {
        let mut current = self.index.elements.get(node)?.parent;
        while let Some(parent) = current {
            let element = &self.index.elements[parent];
            if let Some(class) = element
                .classes
                .split_ascii_whitespace()
                .find(|class| class.starts_with("frag-"))
            {
                return Some(class);
            }
            current = element.parent;
        }
        None
    }

    /// Root element of a scoped block ordinal.
    pub fn block_root(&self, scope: Scope, ordinal: u32) -> Result<usize, &'static str> {
        let block = self
            .index
            .block_index(scope, ordinal)
            .ok_or("Unknown source block")?;
        Ok(self.index.blocks[block].element)
    }
}

/// UTF-16 length of emitted text, the unit of browser DOM offsets.
pub(crate) fn utf16(text: &str) -> u32 {
    u32::try_from(text.encode_utf16().count()).unwrap_or(u32::MAX)
}
