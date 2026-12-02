//! Compact source records and one-time atomization of requested blocks.

use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::OnceLock;

use super::address::{Point, Span};
use super::text::{hyphen_split, space_kind, split_keep_spaces, SP_BREAK, SP_NONE, SP_STICKY};
use super::{Address, Scope, SourceRange};
use crate::dom::LinkKind;

/// Native whitespace and explicit object semantics.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AtomKind {
    /// A word or existing legal hyphen segment.
    Text,
    /// Ordinary collapsible ASCII whitespace.
    Collapsible,
    /// A run made only of NBSP or narrow NBSP.
    Sticky,
    /// Other Unicode whitespace, retaining its original bytes.
    Preserved,
    /// An explicit line break; contributes no `textContent` bytes.
    Break,
    /// An image.
    Image,
    /// One atomic note-reference subtree.
    NoteMarker,
    /// A table row marker before its cells.
    Row,
    /// An empty inline/container or a non-text block terminal.
    Terminal,
}

/// One descendant atom; its text range points into [`SourceIndex::text`].
#[derive(Clone, Debug)]
pub struct Atom {
    /// Wrapping or terminal semantics.
    pub kind: AtomKind,
    /// Original, case-preserving UTF-8 bytes; objects may have an empty range.
    pub text: Range<usize>,
}

#[derive(Debug)]
pub(crate) struct Segment {
    /// `None` is a complete text node; objects are already atomic.
    pub kind: Option<AtomKind>,
    pub text: Range<usize>,
}

#[derive(Debug)]
pub(crate) struct BlockAtoms {
    atoms: Vec<Atom>,
    segment_starts: Vec<u32>,
}

/// A body block or the single semantic block of a note.
#[derive(Debug)]
pub struct SourceBlock {
    /// Body or note stream.
    pub scope: Scope,
    /// Existing block ordinal within that stream.
    pub ordinal: u32,
    /// Root element index.
    pub element: usize,
    /// Semantic text; notes retain the emitter's marker/paragraph separators.
    pub text: Range<usize>,
    pub(crate) segments: Range<usize>,
    pub(crate) atomized: OnceLock<BlockAtoms>,
}

/// An existing semantic element, addressed by `data-kavi-node` in app HTML.
///
/// Parent links retain nested formatting. Resolve its range with
/// [`SourceIndex::element_range`]; `td`/`th` ranges identify original cells.
#[derive(Clone, Debug)]
pub struct Element {
    /// Existing HTML tag, including author block tags.
    pub tag: String,
    /// Existing class attribute (empty when absent).
    pub classes: String,
    /// Parent element in this source, if any.
    pub parent: Option<usize>,
    pub(crate) span: Span,
}

/// One HTML text node, possibly emitted by several adjacent `Inline::Text`s.
/// Resolve source coordinates with [`SourceIndex::run_range`].
#[derive(Clone, Debug)]
pub struct TextRun {
    /// Annotated parent element.
    pub parent: usize,
    /// Zero-based `childNodes` slot in that parent, before page cloning.
    pub child: u32,
    /// Original bytes in [`SourceIndex::text`].
    pub text: Range<usize>,
    pub(crate) span: Span,
}

/// An original link; targets are resolved against the same index's IDs.
#[derive(Clone, Debug)]
pub struct Link {
    /// Annotated anchor element.
    pub element: usize,
    /// Original escaped-at-output link value.
    pub href: String,
    /// Internal, note or external semantics from the parsed document.
    pub kind: LinkKind,
}

/// One original image occurrence, including unresolved resources.
#[derive(Clone, Debug)]
pub struct ImageOccurrence {
    /// Existing annotated image element; resolve its range only when encountered.
    pub element: usize,
    /// Index into the source's block records, retaining body/note scope.
    pub block: usize,
    /// Original resource link as emitted by the semantic visitor.
    pub href: String,
}

/// Span metadata recorded with the original semantic table cell.
#[derive(Clone, Debug)]
pub struct TableCell {
    /// Indexed td/th element.
    pub element: usize,
    /// Indexed row containing this cell.
    pub row: usize,
    /// Indexed table containing this row.
    pub table: usize,
    /// Effective HTML column span, bounded by the browser's 1000-column limit.
    pub colspan: u16,
    /// Effective HTML row span, bounded by the browser's 65534-row limit.
    pub rowspan: u16,
    /// `text-align` emitted on the original cell element, if any.
    pub align: Option<&'static str>,
}

/// Source index belonging to the same process-local owner as its document.
///
/// Loading indexes elements, text nodes and object terminals, not every word.
/// Atom boundaries are materialized once per requested block and then shared.
/// No request for one block tokenizes unrelated body blocks or notes.
#[derive(Debug, Default)]
pub struct SourceIndex {
    /// Semantic text, without case folding or soft-hyphen removal.
    ///
    /// HTML-ignored NULs and the first LF directly inside pre are excluded.
    pub text: String,
    /// Body blocks followed by note blocks, never duplicated for display.
    pub blocks: Vec<SourceBlock>,
    /// Annotated semantic elements in visitor order.
    pub elements: Vec<Element>,
    /// Text-node locations for UTF-8-to-DOM range conversion.
    pub runs: Vec<TextRun>,
    /// First element carrying each nonempty source ID, matching DOM lookup.
    pub ids: BTreeMap<String, usize>,
    /// Original links, including unresolved and external links.
    pub links: Vec<Link>,
    /// Image occurrences in element/block order, sharing the original source.
    pub images: Vec<ImageOccurrence>,
    /// Original table-cell spans in semantic element order.
    pub table_cells: Vec<TableCell>,
    pub(crate) segments: Vec<Segment>,
    pub(crate) body_blocks: usize,
}

impl SourceIndex {
    /// Resolve a fragment, path+fragment or path using the reader's anchor order.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    #[must_use]
    pub fn target(&self, href: &str) -> Option<SourceRange> {
        let element = if let Some((path, fragment)) = href.split_once('#') {
            self.ids.get(fragment).or_else(|| self.ids.get(path))
        } else {
            self.ids.get(href)
        }?;
        self.element_range(*element)
    }

    /// Resolve the boundaries of an existing semantic element. Only blocks
    /// containing nontrivial endpoints need atomization, not its whole subtree.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    #[must_use]
    pub fn element_range(&self, element: usize) -> Option<SourceRange> {
        let span = self.elements.get(element)?.span;
        Some(SourceRange {
            start: self.address(span.start)?,
            end: self.address(span.end)?,
        })
    }

    /// Resolve a text node's source range, atomizing its block on first access.
    ///
    /// Repeated queries reuse that block's atoms. Enumerating all run ranges
    /// deliberately materializes the whole source and is not an opening step.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    #[must_use]
    pub fn run_range(&self, run: usize) -> Option<SourceRange> {
        let span = self.runs.get(run)?.span;
        Some(SourceRange {
            start: self.address(span.start)?,
            end: self.address(span.end)?,
        })
    }

    /// Borrow atoms by index into [`Self::blocks`], computing them on first access.
    ///
    /// An out-of-range index returns `None`; foreign blocks cannot be supplied
    /// to initialize another source's cache.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    #[must_use]
    pub fn atoms(&self, block: usize) -> Option<&[Atom]> {
        Some(&self.atomize(self.blocks.get(block)?).atoms)
    }

    /// Number of blocks whose atoms have actually been requested.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    #[must_use]
    pub fn atomized_blocks(&self) -> usize {
        self.blocks
            .iter()
            .filter(|block| block.atomized.get().is_some())
            .count()
    }

    /// Convert a scoped block ordinal into the index accepted by projection APIs.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    #[must_use]
    pub fn block_index(&self, scope: Scope, ordinal: u32) -> Option<usize> {
        let index = match scope {
            Scope::Body => ordinal as usize,
            Scope::Note(note) if ordinal == 0 => self.body_blocks.checked_add(note as usize)?,
            Scope::Note(_) => return None,
        };
        self.blocks
            .get(index)
            .filter(|block| block.scope == scope && block.ordinal == ordinal)
            .map(|_| index)
    }

    fn block(&self, scope: Scope, ordinal: u32) -> Option<&SourceBlock> {
        self.blocks.get(self.block_index(scope, ordinal)?)
    }

    fn address(&self, point: Point) -> Option<Address> {
        let atom = if let Some(block) = self.block(point.scope, point.block) {
            let segment = point.segment.checked_sub(block.segments.start)?;
            if point.segment > block.segments.end {
                return None;
            }
            if segment == 0 {
                0
            } else {
                *self.atomize(block).segment_starts.get(segment)?
            }
        } else if point.scope == Scope::Body
            && point.block as usize == self.body_blocks
            && point.byte == 0
        {
            0
        } else {
            return None;
        };
        Some(Address {
            scope: point.scope,
            block: point.block,
            atom,
            byte: point.byte,
        })
    }

    fn atomize<'a>(&self, block: &'a SourceBlock) -> &'a BlockAtoms {
        block.atomized.get_or_init(|| {
            #[cfg(all(debug_assertions, feature = "trace_logs"))]
            let started = std::time::Instant::now();
            let mut result = BlockAtoms {
                atoms: Vec::new(),
                segment_starts: Vec::with_capacity(block.segments.len() + 1),
            };
            for segment in &self.segments[block.segments.clone()] {
                result
                    .segment_starts
                    .push(u32::try_from(result.atoms.len()).expect("Source atom exceeds u32"));
                if let Some(kind) = segment.kind {
                    result.atoms.push(Atom {
                        kind,
                        text: segment.text.clone(),
                    });
                    continue;
                }
                let mut offset = segment.text.start;
                for piece in split_keep_spaces(&self.text[segment.text.clone()]) {
                    let kind = space_kind(piece);
                    if kind == SP_NONE {
                        for word in hyphen_split(piece) {
                            result.atoms.push(Atom {
                                kind: AtomKind::Text,
                                text: offset..offset + word.len(),
                            });
                            offset += word.len();
                        }
                    } else {
                        result.atoms.push(Atom {
                            kind: match kind {
                                SP_BREAK => AtomKind::Collapsible,
                                SP_STICKY => AtomKind::Sticky,
                                _ => AtomKind::Preserved,
                            },
                            text: offset..offset + piece.len(),
                        });
                        offset += piece.len();
                    }
                }
            }
            result
                .segment_starts
                .push(u32::try_from(result.atoms.len()).expect("Source atom exceeds u32"));
            #[cfg(all(debug_assertions, feature = "trace_logs"))]
            tracing::debug!(scope = ?block.scope, block = block.ordinal, atoms = result.atoms.len(),
                elapsed_us = started.elapsed().as_micros(), "Source block atomized");
            result
        })
    }

    /// Exclusive end of an element's descendants in visitor (pre-)order.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    #[must_use]
    pub fn subtree_end(&self, element: usize) -> usize {
        element
            + 1
            + self.elements.get(element + 1..).map_or(0, |rest| {
                rest.iter()
                    .take_while(|node| node.parent.is_some_and(|parent| parent >= element))
                    .count()
            })
    }

    /// UTF-8 offset in [`Self::text`] of a boundary; the block end for an atom
    /// ordinal equal to the atom count, and the body end for the EOF address.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    #[must_use]
    pub fn text_offset(&self, address: Address) -> Option<usize> {
        let Some(block) = self.block_index(address.scope, address.block) else {
            return (address.scope == Scope::Body
                && address.block as usize == self.body_blocks
                && address.atom == 0
                && address.byte == 0)
                .then(|| {
                    self.blocks
                        .get(..self.body_blocks)
                        .and_then(<[SourceBlock]>::last)
                        .map_or(0, |last| last.text.end)
                });
        };
        let atoms = self.atoms(block)?;
        if address.atom as usize == atoms.len() {
            return Some(self.blocks[block].text.end);
        }
        let atom = atoms.get(address.atom as usize)?;
        // An object's after-boundary (byte 1) has no text of its own.
        Some(atom.text.start + address.byte.min(atom.text.len()))
    }

    /// Address of a text offset inside `block` (an index into [`Self::blocks`]).
    ///
    /// A start boundary selects the atom containing the offset, after any empty
    /// object at that position; an end boundary selects the atom ending there,
    /// before such an object. Past the last text it is the block end.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    #[must_use]
    pub fn text_address(&self, block: usize, offset: usize, end: bool) -> Option<Address> {
        let record = self.blocks.get(block)?;
        if !record.text.contains(&offset) && offset != record.text.end {
            return None;
        }
        let atoms = self.atoms(block)?;
        let atom = if end && offset > record.text.start {
            atoms.partition_point(|atom| atom.text.end < offset)
        } else {
            atoms.partition_point(|atom| atom.text.end <= offset)
        };
        let byte = atoms
            .get(atom)
            .map_or(0, |atom| offset.saturating_sub(atom.text.start));
        Some(Address {
            scope: record.scope,
            block: record.ordinal,
            atom: u32::try_from(atom).ok()?,
            byte,
        })
    }

    /// Resolve a valid text byte or explicit object boundary in this payload.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    #[must_use]
    pub fn contains(&self, address: Address) -> bool {
        let Some(block) = self.block(address.scope, address.block) else {
            return address.scope == Scope::Body
                && address.atom == 0
                && address.byte == 0
                && address.block as usize == self.body_blocks;
        };
        if address.atom == 0 && address.byte == 0 {
            return true;
        }
        let atoms = &self.atomize(block).atoms;
        if address.atom as usize == atoms.len() {
            return address.byte == 0;
        }
        let Some(atom) = atoms.get(address.atom as usize) else {
            return false;
        };
        let text = &self.text[atom.text.clone()];
        if text.is_empty() {
            address.byte <= 1
        } else {
            text.is_char_boundary(address.byte)
        }
    }
}
