//! Shared complete-unit HTML for isolated measurement and inline page output.

use crate::metrics::units::{UnitContext, UnitInput};
use crate::source::text::units::{TextUnit, UnitKind};
use crate::source::{Scope, SourceIndex};
use crate::style::cascade::NodeKey;
use crate::style::computed::ComputedStyle;
use crate::style::reader::Resolver;
use std::collections::HashMap;
use std::sync::Arc;

/// Opening tag of every complete unit: an ordinary inline span whose
/// `display:inline` and `white-space:pre` come from the shared reader rule.
pub const UNIT_OPEN: &str = "<span class=\"kavi-u\">";
/// Closing tag paired with [`UNIT_OPEN`].
pub const UNIT_CLOSE: &str = "</span>";

/// Encounter-local emitter. Resolved semantic shells are reused within a layout.
pub struct UnitEmitter<'source, 'css> {
    index: &'source SourceIndex,
    style_ids: &'source [(usize, String)],
    resolver: Resolver<'css>,
    width: f32,
    shells: HashMap<usize, String>,
    contexts: HashMap<usize, Arc<UnitContext>>,
}

impl<'source, 'css> UnitEmitter<'source, 'css> {
    /// Use the shared native/browser sheets and the measured root geometry.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    #[must_use]
    pub fn new(
        source: &'source super::IndexedHtml,
        sheets: &[&'css str],
        root: ComputedStyle,
        family: &str,
        width: f32,
    ) -> Self {
        Self {
            index: &source.index,
            style_ids: &source.style_ids,
            resolver: Resolver::new(sheets, root, family),
            width,
            shells: HashMap::new(),
            contexts: HashMap::new(),
        }
    }

    /// Emit the complete styled unit without slicing it at inline element edges.
    ///
    /// The returned HTML always uses ordinary inline spans. The measurement
    /// host isolates its containing row instead of making the output atomic.
    /// Objects and explicit breaks have no text measurement request.
    ///
    /// # Errors
    /// Returns an error for invalid source coverage, unsupported markup or hidden geometry.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn emit(&mut self, unit: &TextUnit) -> Result<Option<UnitInput>, &'static str> {
        if matches!(unit.kind, UnitKind::Break | UnitKind::Object) {
            return Ok(None);
        }
        if (unit.text.is_empty() && unit.empty.is_empty())
            || self.index.text.get(unit.text.clone()).is_none()
            || unit.element >= self.index.elements.len()
        {
            return Err("Invalid text unit source range");
        }
        let note = matches!(unit.source.start.scope, Scope::Note(_));
        let first = self
            .index
            .runs
            .partition_point(|run| run.text.end <= unit.text.start);
        let mut active = Vec::new();
        let mut html = String::from(UNIT_OPEN);
        let mut covered = unit.text.start;
        let mut empty = unit.empty.iter().peekable();
        for run in &self.index.runs[first..] {
            if run.text.start >= unit.text.end {
                break;
            }
            let left = run.text.start.max(unit.text.start);
            let right = run.text.end.min(unit.text.end);
            if left != covered {
                return Err("Incomplete text unit source coverage");
            }
            while let Some(&&node) = empty.peek() {
                let at = self
                    .index
                    .element_range(node)
                    .and_then(|range| self.text_offset(range.start))
                    .ok_or("Missing empty inline position")?;
                if at > left {
                    break;
                }
                self.empty_fragment(node, unit, &mut active, &mut html)?;
                empty.next();
            }
            let mut path = self.path(run.parent);
            let root = path
                .iter()
                .position(|node| *node == unit.element)
                .ok_or("Text unit crossed its semantic paragraph")?;
            path.drain(..=root);
            if unit.kind == UnitKind::Marker {
                for &node in &path {
                    if self.index.elements[node]
                        .classes
                        .split_ascii_whitespace()
                        .any(|s| s == "note-ref")
                        && self.index.elements[node + 1..]
                            .iter()
                            .take_while(|element| {
                                element.parent.is_some_and(|parent| parent >= node)
                            })
                            .any(|element| element.tag == "img")
                    {
                        return Err("Note marker requires object geometry");
                    }
                }
            }
            let shared = active.iter().zip(&path).take_while(|(a, b)| a == b).count();
            for node in active.drain(shared..).rev() {
                self.close(node, &mut html);
            }
            for &node in &path[shared..] {
                html.push_str(&self.fragment_shell(node, unit, note)?);
            }
            active = path;
            if unit.kind == UnitKind::Space {
                if covered == unit.text.start {
                    html.push(' ');
                }
            } else {
                super::escape_attr(&self.index.text[left..right], &mut html);
            }
            covered = right;
        }
        if covered != unit.text.end {
            return Err("Incomplete text unit source coverage");
        }
        for &node in empty {
            self.empty_fragment(node, unit, &mut active, &mut html)?;
        }
        for node in active.into_iter().rev() {
            self.close(node, &mut html);
        }
        html.push_str(UNIT_CLOSE);
        let context = self.context(unit.element, note)?;
        Ok(Some(UnitInput { html, context }))
    }

    /// The shared measurement context of one semantic paragraph: its ancestor
    /// shells and closing tags, reused by every unit of that paragraph and by its
    /// primitive strut, including a paragraph without textual units.
    ///
    /// # Errors
    /// Rejects unknown elements, unsupported tags and hidden geometry.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn context(
        &mut self,
        element: usize,
        note: bool,
    ) -> Result<Arc<UnitContext>, &'static str> {
        if let Some(context) = self.contexts.get(&element) {
            return Ok(Arc::clone(context));
        }
        if element >= self.index.elements.len() {
            return Err("Unknown text unit element");
        }
        let path = self.path(element);
        let mut ancestors = Vec::with_capacity(path.len());
        let mut closing = String::new();
        for &node in &path {
            ancestors.push(self.shell(node, note)?);
        }
        for &node in path.iter().rev() {
            self.close(node, &mut closing);
        }
        let context = Arc::new(UnitContext {
            ancestors,
            closing,
            note,
        });
        self.contexts.insert(element, Arc::clone(&context));
        Ok(context)
    }

    /// Semantic path from the outermost element down to `node`, inclusive.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    #[must_use]
    pub fn context_path(&self, node: usize) -> Vec<usize> {
        self.path(node)
    }

    /// The effective-geometry shell of one context element, exactly as used in
    /// the measurement context of its units.
    ///
    /// # Errors
    /// Rejects unknown elements, unsupported tags and hidden geometry.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn context_shell(&mut self, node: usize, footer: bool) -> Result<String, &'static str> {
        self.shell(node, footer)
    }

    /// Inline shells between an object unit's paragraph and its terminal element,
    /// with the same edge rules as textual units: `(opening, closing)`, inside
    /// the ordinary unit wrapper.
    ///
    /// # Errors
    /// Rejects a terminal outside the unit's paragraph or unsupported markup.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn object_shells(
        &mut self,
        unit: &TextUnit,
        terminal: usize,
    ) -> Result<(String, String), &'static str> {
        let note = matches!(unit.source.start.scope, Scope::Note(_));
        let mut path = self.path(terminal);
        let root = path
            .iter()
            .position(|element| *element == unit.element)
            .ok_or("Object crossed its semantic paragraph")?;
        path.drain(..=root);
        path.pop();
        let mut open = String::from(UNIT_OPEN);
        let mut close = String::new();
        for &element in &path {
            open.push_str(&self.fragment_shell(element, unit, note)?);
        }
        for &element in path.iter().rev() {
            self.close(element, &mut close);
        }
        close.push_str(UNIT_CLOSE);
        Ok((open, close))
    }

    fn empty_fragment(
        &mut self,
        node: usize,
        unit: &TextUnit,
        active: &mut Vec<usize>,
        html: &mut String,
    ) -> Result<(), &'static str> {
        let note_scope = matches!(unit.source.start.scope, Scope::Note(_));
        for current in node..self.index.elements.len() {
            if current != node
                && self.index.elements[current]
                    .parent
                    .is_none_or(|parent| parent < node)
            {
                break;
            }
            let mut path = self.path(current);
            let root = path
                .iter()
                .position(|node| *node == unit.element)
                .ok_or("Empty inline crossed its semantic paragraph")?;
            path.drain(..=root);
            let shared = active.iter().zip(&path).take_while(|(a, b)| a == b).count();
            for node in active.drain(shared..).rev() {
                self.close(node, html);
            }
            for &node in &path[shared..] {
                html.push_str(&self.fragment_shell(node, unit, note_scope)?);
            }
            *active = path;
        }
        Ok(())
    }

    fn fragment_shell(
        &mut self,
        node: usize,
        unit: &TextUnit,
        note_scope: bool,
    ) -> Result<String, &'static str> {
        let mut shell = self.shell(node, note_scope)?;
        let range = self
            .index
            .element_range(node)
            .ok_or("Missing inline source range")?;
        let start = self
            .text_offset(range.start)
            .ok_or("Missing inline start")?;
        let end = self.text_offset(range.end).ok_or("Missing inline end")?;
        shell.truncate(shell.len() - 2);
        if unit.text.start > start {
            shell.push_str(
                "margin-left:0!important;padding-left:0!important;border-left-width:0!important;",
            );
        }
        if unit.text.end < end {
            shell.push_str("margin-right:0!important;padding-right:0!important;border-right-width:0!important;");
        }
        shell.push_str("\">");
        Ok(shell)
    }

    fn text_offset(&self, address: crate::source::Address) -> Option<usize> {
        let block = self.index.block_index(address.scope, address.block)?;
        let atoms = self.index.atoms(block)?;
        if address.atom as usize == atoms.len() {
            return Some(self.index.blocks[block].text.end);
        }
        let atom = atoms.get(address.atom as usize)?;
        Some(atom.text.start + address.byte)
    }

    fn path(&self, node: usize) -> Vec<usize> {
        let mut path = Vec::new();
        let mut current = Some(node);
        while let Some(node) = current {
            path.push(node);
            current = self.index.elements[node].parent;
        }
        path.reverse();
        path
    }

    fn close(&self, node: usize, out: &mut String) {
        out.push_str("</");
        out.push_str(&self.index.elements[node].tag);
        out.push('>');
    }

    fn style_id(&self, node: usize) -> Option<&'source str> {
        let ids = self.style_ids;
        ids.binary_search_by_key(&node, |(node, _)| *node)
            .ok()
            .map(|index| ids[index].1.as_str())
    }

    /// Resolve the same paragraph geometry used by the measurement/output context.
    ///
    /// # Errors
    /// Rejects unknown source elements and hidden geometry.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn style(&mut self, node: usize, note_scope: bool) -> Result<ComputedStyle, &'static str> {
        self.resolve_style(node, note_scope, true)
    }

    /// Resolve declared container geometry without the text-only height restriction.
    ///
    /// # Errors
    /// Rejects unknown source elements and hidden geometry.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn box_style(
        &mut self,
        node: usize,
        note_scope: bool,
    ) -> Result<ComputedStyle, &'static str> {
        self.resolve_style(node, note_scope, false)
    }

    fn resolve_style(
        &mut self,
        node: usize,
        note_scope: bool,
        textual: bool,
    ) -> Result<ComputedStyle, &'static str> {
        if node >= self.index.elements.len() {
            return Err("Unknown text unit element");
        }
        let path = self.path(node);
        let mut chain = vec![NodeKey {
            tag: "body",
            classes: "",
            id: "",
        }];
        if note_scope {
            chain.push(NodeKey {
                tag: "div",
                classes: "kavi-foot",
                id: "",
            });
        }
        chain.extend(path.iter().map(|&node| {
            let element = &self.index.elements[node];
            NodeKey {
                tag: &element.tag,
                classes: &element.classes,
                id: self.style_id(node).unwrap_or(""),
            }
        }));
        let style = self.resolver.resolve(&chain, self.width, textual);
        if style.display_none {
            return Err("Hidden text unit source");
        }
        Ok(style)
    }

    fn shell(&mut self, node: usize, note_scope: bool) -> Result<String, &'static str> {
        if let Some(shell) = self.shells.get(&node) {
            return Ok(shell.clone());
        }
        let style = self.style(node, note_scope)?;
        let element = &self.index.elements[node];
        if !matches!(
            element.tag.as_str(),
            "section"
                | "div"
                | "p"
                | "li"
                | "dd"
                | "dt"
                | "pre"
                | "blockquote"
                | "table"
                | "thead"
                | "tbody"
                | "tfoot"
                | "tr"
                | "td"
                | "th"
                | "ul"
                | "ol"
                | "h1"
                | "h2"
                | "h3"
                | "h4"
                | "h5"
                | "h6"
                | "em"
                | "strong"
                | "u"
                | "s"
                | "sub"
                | "sup"
                | "code"
                | "span"
                | "a"
        ) {
            return Err("Invalid semantic text unit tag");
        }
        let family = &self.resolver.diagnostics.families[usize::from(style.font_family)];
        let mut out = format!("<{} class=\"", element.tag);
        super::escape_attr(&element.classes, &mut out);
        out.push('"');
        if let Some(id) = self.style_id(node) {
            out.push_str(" id=\"");
            super::escape_attr(id, &mut out);
            out.push('"');
        }
        if let Some(link) = self.index.links.iter().find(|link| link.element == node) {
            out.push_str(" href=\"");
            super::escape_attr(&link.href, &mut out);
            out.push('"');
        }
        out.push_str(" style=\"");
        super::escape_attr(&style.geometry_css(family), &mut out);
        out.push_str("\">");
        self.shells.insert(node, out.clone());
        Ok(out)
    }
}
