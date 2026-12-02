//! Encountered source blocks as addressed layout items with their box costs.
//!
//! One body block (or one note) is split into its paragraphs of complete
//! units, block images, fixed-height terminals and tables, in source order.
//! Paragraph widths and vertical costs follow the ready-page composer: shells
//! above the block root carry no box, a container's top (bottom) box belongs
//! to the paragraph that starts (ends) with it, and objects, terminals and
//! tables are presented and charged by their own boxes only.

use std::collections::HashMap;
use std::sync::Arc;

use super::cursor::text::{Entry, Layout};
use super::{AVOID_INSIDE, BREAK_AFTER, BREAK_BEFORE};
use crate::html::units::UnitEmitter;
use crate::metrics::units::{UnitContext, UnitExtent};
use crate::source::text::units::{units, TextUnit, UnitKind};
use crate::source::{Scope, SourceIndex, SourceRange};
use crate::style::computed::ComputedStyle;
use crate::style::TextAlign;

/// One paragraph of complete units and its resolved box geometry.
pub struct Para {
    /// Semantic paragraph element.
    pub element: usize,
    /// Source units in order; object and note-reference geometry is bound later.
    pub entries: Vec<Entry>,
    /// Shared measurement context, also the key of the paragraph's strut.
    pub context: Arc<UnitContext>,
    /// Available line width after the insets of the block root and containers.
    pub width: f32,
    /// First-line indentation.
    pub indent: f32,
    /// Vertical cost charged at the first line, including starting containers.
    pub before: f32,
    /// Vertical cost charged at the last line, including ending containers.
    pub after: f32,
    /// Native alignment.
    pub align: TextAlign,
}

impl Para {
    crate::traceable_const! {
    /// Line geometry with the paragraph's measured primitive strut.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    #[must_use]
    pub fn layout(&self, strut: UnitExtent) -> Layout {
        Layout {
            width: self.width,
            indent: self.indent,
            strut,
            before: self.before,
            after: self.after,
            align: self.align,
        }
    }
    }
}

/// One layout item of a block in source order.
#[derive(Clone, Copy, Debug)]
pub enum Item {
    /// A paragraph, by its index in [`Prepared::paragraphs`].
    Text(usize),
    /// A block image element, measured in its own host.
    Object(usize),
    /// A fixed-height terminal element and its declared box height.
    Leaf(usize, f32),
    /// A table element, measured whole in its host.
    Table(usize),
}

/// Page-break flags of one element over its first and last items.
#[derive(Clone, Copy, Debug)]
pub struct Break {
    /// First item presenting the element.
    pub first: usize,
    /// Last item presenting the element.
    pub last: usize,
    /// [`BREAK_BEFORE`], [`BREAK_AFTER`] and [`AVOID_INSIDE`] bits.
    pub flags: u8,
}

/// One encountered block, prepared without any browser measurement.
pub struct Prepared {
    /// Body or note stream.
    pub scope: Scope,
    /// Block ordinal in its scope.
    pub ordinal: u32,
    /// Layout items in source order.
    pub items: Vec<Item>,
    /// Paragraphs referenced by [`Item::Text`].
    pub paragraphs: Vec<Para>,
    /// Elements with page-break flags.
    pub breaks: Vec<Break>,
    /// Whether the block contains an image or table measured by a host.
    pub hosted: bool,
}

const PARAGRAPH_TAGS: [&str; 11] = [
    "p", "li", "dd", "dt", "pre", "h1", "h2", "h3", "h4", "h5", "h6",
];

fn inline(tag: &str) -> bool {
    matches!(
        tag,
        "a" | "em" | "strong" | "u" | "s" | "sub" | "sup" | "code" | "span" | "br" | "img"
    )
}

fn flags(style: &ComputedStyle) -> u8 {
    u8::from(style.break_before) * BREAK_BEFORE
        + u8::from(style.break_after) * BREAK_AFTER
        + u8::from(style.break_inside_avoid) * AVOID_INSIDE
}

/// Content width of a box inside `width`: auto margins count as zero and a
/// percentage maximum width limits the content box.
fn content(width: f32, style: &ComputedStyle) -> f32 {
    let inner = width - style.horizontal_inset();
    style
        .max_width_fraction
        .map_or(inner, |fraction| inner.min(fraction * width))
}

struct Walk<'i, 'e, 's, 'c> {
    index: &'i SourceIndex,
    emitter: &'e mut UnitEmitter<'s, 'c>,
    note: bool,
    root: usize,
    prepared: Prepared,
    /// Open elements from the block root down: element, content width, subtree end.
    stack: Vec<(usize, f32, usize)>,
    /// Flagged elements and the items they present.
    flagged: HashMap<usize, Break>,
    /// Elements whose flags were already resolved.
    resolved: HashMap<usize, u8>,
    /// Source units of the block and the next unconsumed one.
    units: Vec<TextUnit>,
    next: usize,
}

impl Walk<'_, '_, '_, '_> {
    fn range(&self, element: usize) -> Result<SourceRange, &'static str> {
        self.index
            .element_range(element)
            .ok_or("Unknown block element")
    }

    /// Whether an element has text or an image in its subtree.
    fn visible(&self, element: usize) -> Result<bool, &'static str> {
        let range = self.range(element)?;
        let text = self.index.text_offset(range.start) != self.index.text_offset(range.end);
        let end = self.index.subtree_end(element);
        Ok(text || (element..end).any(|node| self.index.elements[node].tag == "img"))
    }

    /// Whether an element holds inline content only.
    fn inline_only(&self, element: usize) -> bool {
        let end = self.index.subtree_end(element);
        (element + 1..end).all(|node| inline(&self.index.elements[node].tag))
    }

    /// Record an item presenting every open element and the item's own element.
    fn record(&mut self, element: usize, item: Item) -> Result<(), &'static str> {
        let position = self.prepared.items.len();
        self.prepared.items.push(item);
        let nodes: Vec<usize> = self
            .stack
            .iter()
            .map(|(node, _, _)| *node)
            .chain(std::iter::once(element))
            .collect();
        for node in nodes {
            let bits = if let Some(bits) = self.resolved.get(&node) {
                *bits
            } else {
                let style = self
                    .emitter
                    .box_style(node, self.note)
                    .map_err(|_| "Hidden block geometry")?;
                let bits = flags(&style);
                self.resolved.insert(node, bits);
                bits
            };
            if bits == 0 {
                continue;
            }
            self.flagged
                .entry(node)
                .and_modify(|entry| entry.last = position)
                .or_insert(Break {
                    first: position,
                    last: position,
                    flags: bits,
                });
        }
        Ok(())
    }

    /// Consume the block's units inside `range`; skipped units outside every
    /// item may only be collapsible spaces or empty terminal objects.
    fn take(&mut self, range: SourceRange) -> Result<Vec<Entry>, &'static str> {
        let mut entries = Vec::new();
        while let Some(unit) = self.units.get(self.next) {
            if unit.source.start >= range.end {
                break;
            }
            self.next += 1;
            if unit.source.start < range.start {
                if !matches!(unit.kind, UnitKind::Space | UnitKind::Object) {
                    return Err("Block text outside its paragraphs");
                }
                continue;
            }
            entries.push(Entry {
                unit: unit.clone(),
                input: None,
                object: None,
                note: None,
            });
        }
        Ok(entries)
    }

    /// Skip the units presented by an object, terminal or table item.
    fn skip(&mut self, element: usize) -> Result<(), &'static str> {
        let range = self.range(element)?;
        while self
            .units
            .get(self.next)
            .is_some_and(|unit| unit.source.start < range.end)
        {
            self.next += 1;
        }
        Ok(())
    }

    fn paragraph(&mut self, element: usize, width: f32) -> Result<(), &'static str> {
        let range = self.range(element)?;
        let mut entries = self.take(range)?;
        for entry in &mut entries {
            entry.input = self
                .emitter
                .emit(&entry.unit)
                .map_err(|_| "Invalid paragraph unit")?;
        }
        let style = self
            .emitter
            .style(element, self.note)
            .map_err(|_| "Hidden paragraph geometry")?;
        let mut before = style.before();
        let mut after = style.after();
        for index in 0..self.stack.len() {
            let (node, _, _) = self.stack[index];
            let container = self.range(node)?;
            let box_style = self
                .emitter
                .box_style(node, self.note)
                .map_err(|_| "Hidden container geometry")?;
            if container.start == range.start {
                before += box_style.before();
            }
            if container.end == range.end {
                after += box_style.after();
            }
        }
        let context = self
            .emitter
            .context(element, self.note)
            .map_err(|_| "Invalid paragraph context")?;
        self.prepared.paragraphs.push(Para {
            element,
            entries,
            context,
            width: content(width, &style),
            indent: style.text_indent,
            before,
            after,
            align: style.align,
        });
        let paragraph = self.prepared.paragraphs.len() - 1;
        self.record(element, Item::Text(paragraph))
    }

    fn run(&mut self, column: f32) -> Result<(), &'static str> {
        let end = self.index.subtree_end(self.root);
        let mut node = self.root;
        while node < end {
            while self.stack.last().is_some_and(|(_, _, open)| *open <= node) {
                self.stack.pop();
            }
            let width = self.stack.last().map_or(column, |(_, width, _)| *width);
            let tag = self.index.elements[node].tag.as_str();
            let skip = self.index.subtree_end(node);
            if tag == "table" || tag == "img" {
                self.prepared.hosted = true;
                let item = if tag == "img" {
                    Item::Object(node)
                } else {
                    Item::Table(node)
                };
                self.skip(node)?;
                self.record(node, item)?;
                node = skip;
                continue;
            }
            if inline(tag) {
                return Err("Inline content outside a paragraph");
            }
            if !self.visible(node)? {
                let style = self
                    .emitter
                    .box_style(node, self.note)
                    .map_err(|_| "Hidden terminal geometry")?;
                let height = style.before() + style.height.unwrap_or(0.0) + style.after();
                self.skip(node)?;
                self.record(node, Item::Leaf(node, height))?;
                node = skip;
                continue;
            }
            if PARAGRAPH_TAGS.contains(&tag) || self.inline_only(node) {
                if (node + 1..skip).any(|inner| self.index.elements[inner].tag == "img") {
                    self.prepared.hosted = true;
                }
                self.paragraph(node, width)?;
                node = skip;
                continue;
            }
            let style = self
                .emitter
                .box_style(node, self.note)
                .map_err(|_| "Hidden container geometry")?;
            self.stack.push((node, content(width, &style), skip));
            node += 1;
        }
        while let Some(unit) = self.units.get(self.next) {
            if !matches!(unit.kind, UnitKind::Space | UnitKind::Object) {
                return Err("Block text outside its paragraphs");
            }
            self.next += 1;
        }
        Ok(())
    }
}

/// Split one encountered block or note into layout items.
///
/// `column` is the canonical column width. Notes are laid out in the footer
/// context. Units receive their shared-emitter inputs here; object extents,
/// note references and struts are bound by the measurement owner.
///
/// # Errors
/// Rejects unknown blocks, hidden geometry, unsupported markup and text
/// outside the recognized paragraphs.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn prepare(
    index: &SourceIndex,
    emitter: &mut UnitEmitter<'_, '_>,
    scope: Scope,
    ordinal: u32,
    column: f32,
) -> Result<Prepared, &'static str> {
    let block = index
        .block_index(scope, ordinal)
        .ok_or("Unknown source block")?;
    let root = index.blocks[block].element;
    let note = matches!(scope, Scope::Note(_));
    let mut walk = Walk {
        index,
        emitter,
        note,
        root,
        prepared: Prepared {
            scope,
            ordinal,
            items: Vec::new(),
            paragraphs: Vec::new(),
            breaks: Vec::new(),
            hosted: false,
        },
        stack: Vec::new(),
        flagged: HashMap::new(),
        resolved: HashMap::new(),
        units: units(index, block).ok_or("Unknown source block")?,
        next: 0,
    };
    if note {
        // A note is one flattened paragraph, including an empty one.
        walk.prepared.hosted =
            (root..index.subtree_end(root)).any(|node| index.elements[node].tag == "img");
        walk.paragraph(root, column)?;
    } else {
        walk.run(column)?;
    }
    let mut breaks: Vec<Break> = walk.flagged.into_values().collect();
    breaks.sort_by_key(|entry| (entry.first, entry.last));
    walk.prepared.breaks = breaks;
    #[cfg(all(debug_assertions, feature = "trace_logs"))]
    tracing::trace!(
        ?scope,
        ordinal,
        items = walk.prepared.items.len(),
        paragraphs = walk.prepared.paragraphs.len(),
        hosted = walk.prepared.hosted,
        "Block prepared"
    );
    Ok(walk.prepared)
}
