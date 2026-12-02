//! Encounter-local text units with source coverage across inline text nodes.

use super::hyphen_split;
use crate::source::{Address, AtomKind, SourceIndex, SourceRange};
use std::{collections::BTreeMap, ops::Range};

/// Existing text-break and whitespace semantics, independent of metric mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UnitKind {
    /// A complete segment between legal breaks, including nested styling.
    Text,
    /// One collapsible space; line assembly omits leading/trailing space units.
    Space,
    /// Nonbreaking whitespace, kept separate for native grouping.
    Sticky,
    /// Other whitespace whose bytes must be preserved.
    Preserved,
    /// One complete textual note-reference subtree.
    Marker,
    /// Explicit line break, without a text advance.
    Break,
    /// An image, image-bearing marker or block terminal owned by its geometry consumer.
    Object,
}

/// A complete measured segment, before style resolution and HTML emission.
#[derive(Clone, Debug)]
pub struct TextUnit {
    /// Meaning used by the native line generator.
    pub kind: UnitKind,
    /// Whether the existing text rules permit a break before this metric unit.
    /// A marker inside a word is measurable separately but does not create a break.
    pub break_before: bool,
    /// Original half-open source coverage, never a generated-fragment address.
    /// Text-byte ends follow the equivalent-boundary contract of [`Address`].
    pub source: SourceRange,
    /// Semantic paragraph/cell used by the text-unit emitter.
    pub element: usize,
    /// UTF-8 bytes in the immutable source's text buffer.
    pub text: Range<usize>,
    /// Empty inline subtrees retained inside this unbroken unit.
    pub(crate) empty: Vec<usize>,
}

/// Split one encountered block without treating inline element edges as breaks.
///
/// Existing atoms and addresses are retained. Empty inline elements do not
/// introduce breaks. Images (including image-bearing note markers) remain
/// explicit geometry demands; no unrelated block is atomized.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
#[must_use]
pub fn units(index: &SourceIndex, block: usize) -> Option<Vec<TextUnit>> {
    let builder = UnitContext::new(index, block)?;
    let atoms = builder.atoms;
    let mut result = Vec::new();
    let mut first = 0;
    while first < atoms.len() {
        let atom = &atoms[first];
        let element = builder.element_at(first);
        let mut content = first;
        while content < atoms.len()
            && builder.transparent(content)
            && builder.element_at(content) == element
        {
            content += 1;
        }
        let text_kind = atoms
            .get(content)
            .filter(|_| builder.element_at(content) == element)
            .map(|atom| atom.kind);
        let word = text_kind == Some(AtomKind::Text);
        let space = text_kind.is_some_and(is_space);
        if (word || space)
            && (atom.kind == AtomKind::Text || is_space(atom.kind) || builder.transparent(first))
        {
            first = builder.append_group(first, content, element, word, &mut result)?;
        } else if builder.transparent(first) {
            result.push(builder.make(
                UnitKind::Text,
                element,
                first..content,
                atom.text.clone(),
                true,
            )?);
            first = content;
        } else {
            result.push(builder.terminal_unit(first, element)?);
            first += 1;
        }
    }
    bind_breaks(index, &mut result);
    Some(result)
}

struct UnitContext<'a> {
    index: &'a SourceIndex,
    source: &'a crate::source::SourceBlock,
    atoms: &'a [crate::source::Atom],
    terminals: BTreeMap<usize, usize>,
}

impl<'a> UnitContext<'a> {
    fn new(index: &'a SourceIndex, block: usize) -> Option<Self> {
        let source = index.blocks.get(block)?;
        let atoms = index.atoms(block)?;
        let address = |atom, byte| address(source, atom, byte);
        let mut terminals = BTreeMap::new();
        for (node, element) in index.elements.iter().enumerate().skip(source.element) {
            if node != source.element && element.parent.is_none_or(|parent| parent < source.element)
            {
                break;
            }
            if !inline(&element.tag) && !matches!(element.tag.as_str(), "br" | "img") {
                continue;
            }
            let range = index.element_range(node)?;
            let atom = range.start.atom as usize;
            if range.start.scope == source.scope
                && range.start.block == source.ordinal
                && range.start.byte == 0
                && range.end == address(atom + 1, 0)?
                && atoms.get(atom).is_some_and(|atom| {
                    matches!(
                        atom.kind,
                        AtomKind::Terminal
                            | AtomKind::NoteMarker
                            | AtomKind::Break
                            | AtomKind::Image
                    )
                })
            {
                terminals.entry(atom).or_insert(node);
            }
        }

        Some(Self {
            index,
            source,
            atoms,
            terminals,
        })
    }

    fn transparent(&self, i: usize) -> bool {
        let Self {
            index,
            atoms,
            terminals,
            ..
        } = self;
        atoms[i].kind == AtomKind::Terminal
            && atoms[i].text.is_empty()
            && terminals.get(&i).is_some_and(|&node| {
                index.elements[node + 1..]
                    .iter()
                    .take_while(|element| element.parent.is_some_and(|parent| parent >= node))
                    .all(|element| inline(&element.tag))
            })
    }

    fn element_at(&self, i: usize) -> usize {
        let Self {
            index,
            source,
            atoms,
            terminals,
        } = self;
        terminals.get(&i).map_or_else(
            || paragraph(index, atoms[i].text.start, source.element),
            |&node| paragraph_node(index, node, source.element),
        )
    }

    fn make(
        &self,
        kind: UnitKind,
        element: usize,
        group: Range<usize>,
        text: Range<usize>,
        final_piece: bool,
    ) -> Option<TextUnit> {
        let Self {
            source,
            atoms,
            terminals,
            ..
        } = self;
        let address = |atom, byte| address(source, atom, byte);
        let empty: Vec<_> = terminals
            .range(group.clone())
            .filter(|(i, _)| {
                let pos = atoms[**i].text.start;
                self.transparent(**i)
                    && pos >= text.start
                    && (pos < text.end || (final_piece && pos == text.end))
            })
            .map(|(&atom, &node)| (atom, node))
            .collect();
        let mut left =
            group.start + atoms[group.clone()].partition_point(|atom| atom.text.end <= text.start);
        let mut right = group.start + atoms[group].partition_point(|atom| atom.text.end < text.end);
        if let Some((first, _)) = empty.first() {
            left = left.min(*first);
        }
        if let Some((last, _)) = empty.last() {
            right = right.max(*last);
        }
        let end = if self.transparent(right) {
            address(right + 1, 0)?
        } else {
            address(right, text.end - atoms[right].text.start)?
        };
        Some(TextUnit {
            kind,
            break_before: true,
            element,
            source: SourceRange {
                start: address(left, text.start - atoms[left].text.start)?,
                end,
            },
            text,
            empty: empty.into_iter().map(|(_, node)| node).collect(),
        })
    }

    fn append_group(
        &self,
        first: usize,
        content: usize,
        element: usize,
        word: bool,
        result: &mut Vec<TextUnit>,
    ) -> Option<usize> {
        let Self { index, atoms, .. } = self;
        let atom = &atoms[first];
        let space = !word;
        let mut end = content + 1;
        while end < atoms.len()
            && (self.transparent(end)
                || (word && atoms[end].kind == AtomKind::Text)
                || (space && is_space(atoms[end].kind)))
            && atoms[end - 1].text.end == atoms[end].text.start
            && self.element_at(end) == element
        {
            end += 1;
        }
        let stop = atoms[end - 1].text.end;
        let text = &index.text[atom.text.start..stop];
        let mut offset = atom.text.start;
        if word {
            for piece in hyphen_split(text) {
                let start = offset;
                offset += piece.len();
                result.push(self.make(
                    UnitKind::Text,
                    element,
                    first..end,
                    start..offset,
                    offset == stop,
                )?);
            }
        } else {
            while offset < stop {
                let kind = whitespace(index.text[offset..stop].chars().next()?);
                let length = index.text[offset..stop]
                    .char_indices()
                    .find(|(_, ch)| whitespace(*ch) != kind)
                    .map_or(stop - offset, |(at, _)| at);
                result.push(self.make(
                    kind,
                    element,
                    first..end,
                    offset..offset + length,
                    offset + length == stop,
                )?);
                offset += length;
            }
        }

        Some(end)
    }

    fn terminal_unit(&self, first: usize, element: usize) -> Option<TextUnit> {
        let Self {
            index,
            source,
            atoms,
            terminals,
        } = self;
        let atom = &atoms[first];
        let address = |atom, byte| address(source, atom, byte);
        let kind = match atom.kind {
            AtomKind::NoteMarker => {
                let image = terminals.get(&first).is_some_and(|&node| {
                    index.elements[node + 1..]
                        .iter()
                        .take_while(|element| element.parent.is_some_and(|parent| parent >= node))
                        .any(|element| element.tag == "img")
                });
                if image {
                    UnitKind::Object
                } else {
                    UnitKind::Marker
                }
            }
            AtomKind::Break => UnitKind::Break,
            _ => UnitKind::Object,
        };
        let mut empty = Vec::new();
        if kind == UnitKind::Marker {
            if let Some(&root) = terminals.get(&first) {
                if atom.text.is_empty() {
                    empty.push(root);
                } else {
                    for (node, child) in index.elements.iter().enumerate().skip(root + 1) {
                        if child.parent.is_none_or(|parent| parent < root) {
                            break;
                        }
                        if empty
                            .last()
                            .is_some_and(|last| child.parent.is_some_and(|parent| parent >= *last))
                        {
                            continue;
                        }
                        let range = index.element_range(node)?;
                        if inline(&child.tag) && range.start == range.end {
                            empty.push(node);
                        }
                    }
                }
            }
        }
        Some(TextUnit {
            kind,
            break_before: true,
            element,
            source: SourceRange {
                start: address(first, 0)?,
                end: address(first + 1, 0)?,
            },
            text: atom.text.clone(),
            empty,
        })
    }
}

fn address(source: &crate::source::SourceBlock, atom: usize, byte: usize) -> Option<Address> {
    Some(Address {
        scope: source.scope,
        block: source.ordinal,
        atom: u32::try_from(atom).ok()?,
        byte,
    })
}

fn bind_breaks(index: &SourceIndex, result: &mut [TextUnit]) {
    for i in 1..result.len() {
        let previous = &result[i - 1];
        let current = &result[i];
        let marker_join = previous.element == current.element
            && matches!(previous.kind, UnitKind::Text | UnitKind::Marker)
            && matches!(current.kind, UnitKind::Text | UnitKind::Marker)
            && (previous.kind == UnitKind::Marker || current.kind == UnitKind::Marker);
        let text = &index.text[previous.text.clone()];
        let after_hyphen = text.ends_with('-')
            && text.chars().rev().nth(1).is_some_and(char::is_alphanumeric)
            && index.text[current.text.clone()]
                .chars()
                .next()
                .is_some_and(char::is_alphanumeric);
        result[i].break_before = !marker_join || after_hyphen;
    }
}
fn inline(tag: &str) -> bool {
    matches!(
        tag,
        "a" | "em" | "strong" | "u" | "s" | "sub" | "sup" | "code" | "span"
    )
}

const fn is_space(kind: AtomKind) -> bool {
    matches!(
        kind,
        AtomKind::Collapsible | AtomKind::Sticky | AtomKind::Preserved
    )
}

const fn whitespace(ch: char) -> UnitKind {
    match ch {
        ' ' | '\t' | '\r' | '\n' => UnitKind::Space,
        '\u{a0}' | '\u{202f}' => UnitKind::Sticky,
        _ => UnitKind::Preserved,
    }
}

fn paragraph(index: &SourceIndex, offset: usize, fallback: usize) -> usize {
    let position = index.runs.partition_point(|run| run.text.end <= offset);
    let Some(run) = index
        .runs
        .get(position)
        .filter(|run| run.text.start <= offset)
    else {
        return fallback;
    };
    paragraph_node(index, run.parent, fallback)
}

fn paragraph_node(index: &SourceIndex, mut current: usize, fallback: usize) -> usize {
    loop {
        let element = &index.elements[current];
        if current == fallback
            || matches!(
                element.tag.as_str(),
                "p" | "li"
                    | "dd"
                    | "dt"
                    | "pre"
                    | "td"
                    | "th"
                    | "h1"
                    | "h2"
                    | "h3"
                    | "h4"
                    | "h5"
                    | "h6"
            )
        {
            return current;
        }
        let Some(parent) = element.parent else {
            return fallback;
        };
        current = parent;
    }
}
