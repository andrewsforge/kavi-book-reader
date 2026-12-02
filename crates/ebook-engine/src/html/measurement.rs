//! Addressed measurement hosts: the encountered image contexts and tables of
//! one body block or note, written without the full-book source DOM.
//!
//! An inline image keeps only its path from the block root, as in the existing
//! one-atom slice; a block image is its own block; a table is written whole
//! with its ancestors inside the block, for intrinsic grid and row bands.
//! Unrelated blocks, tables and notes are never included.

use super::page::Piece;
use super::subtree::{Resources, Shell, Writer};
use super::IndexedHtml;
use crate::source::Scope;

/// One image-bearing terminal measured in its own context.
#[derive(Debug, serde::Serialize)]
pub struct ImageHost {
    /// The image, or the image-bearing note marker.
    pub element: usize,
    /// Canonical descendant atom of the terminal.
    pub atom: u32,
    /// `block` for a block image or cover, `inline` otherwise.
    pub kind: &'static str,
    /// The terminal inside its block ancestors.
    pub html: String,
}

/// A block ancestor between an encountered table and its block root.
#[derive(Debug, serde::Serialize)]
pub struct Ancestor {
    /// Indexed ancestor element.
    pub element: usize,
    /// First descendant atom.
    pub first: u32,
    /// Exclusive end atom.
    pub end: u32,
    /// Whether the ancestor is split with its content at a page seam.
    pub split: bool,
}

/// One encountered table, written whole inside its block ancestors.
#[derive(Debug, serde::Serialize)]
pub struct TableHost {
    /// Indexed table element.
    pub element: usize,
    /// First descendant atom of the table.
    pub first: u32,
    /// Exclusive end atom of the table.
    pub end: u32,
    /// Table and ancestor markup.
    pub html: String,
    /// Ancestors from the table's parent up to the block root.
    pub ancestors: Vec<Ancestor>,
    /// Images inside the table, fitted in this host before its grid is read.
    pub images: Vec<usize>,
}

/// Measurement input of one encountered body block or note.
#[derive(Debug, serde::Serialize)]
pub struct Host {
    /// Annotated root of the original block in the visible semantic document.
    pub container: usize,
    /// Note ordinal, or `None` for the body.
    pub note: Option<u32>,
    /// Body block ordinal; zero in a note.
    pub block: u32,
    /// Authored-style scope class of the block, applied by its wrapper.
    pub scope: Option<String>,
    /// Image contexts outside tables.
    pub images: Vec<ImageHost>,
    /// Encountered tables.
    pub tables: Vec<TableHost>,
}

/// Write the measurement host of one encountered block or note.
///
/// Returns `None` when the block has no image or table.
///
/// # Errors
/// Rejects unknown blocks and elements outside their block.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn host(
    source: &IndexedHtml,
    scope: Scope,
    ordinal: u32,
    resources: &Resources<'_>,
) -> Result<Option<Host>, &'static str> {
    let writer = Writer::new(source, resources);
    let index = &source.index;
    let block = index
        .block_index(scope, ordinal)
        .ok_or("Unknown measurement block")?;
    let root = index.blocks[block].element;
    let end = index.subtree_end(root);
    let tables: Vec<usize> = (root..end)
        .filter(|&node| index.elements[node].tag == "table")
        .collect();
    let mut host = Host {
        container: root,
        note: match scope {
            Scope::Body => None,
            Scope::Note(note) => Some(note),
        },
        block: ordinal,
        scope: writer.fragment_scope(root).map(str::to_owned),
        images: Vec::new(),
        tables: Vec::with_capacity(tables.len()),
    };
    for &table in &tables {
        host.tables.push(table_host(&writer, root, table)?);
    }
    let first = index.images.partition_point(|image| image.block < block);
    for image in index.images[first..]
        .iter()
        .take_while(|image| image.block == block)
    {
        if let Some(table) = host
            .tables
            .iter_mut()
            .find(|table| within(index, image.element, table.element))
        {
            table.images.push(image.element);
            continue;
        }
        let terminal = (root..image.element)
            .rev()
            .find(|&node| {
                within(index, image.element, node)
                    && index.elements[node]
                        .classes
                        .split_ascii_whitespace()
                        .any(|class| class == "note-ref")
            })
            .unwrap_or(image.element);
        if host.images.iter().all(|known| known.element != terminal) {
            host.images.push(image_host(&writer, root, terminal)?);
        }
    }
    #[cfg(all(debug_assertions, feature = "trace_logs"))]
    tracing::trace!(
        ?scope,
        ordinal,
        images = host.images.len(),
        tables = host.tables.len(),
        bytes = host
            .images
            .iter()
            .map(|image| image.html.len())
            .chain(host.tables.iter().map(|table| table.html.len()))
            .sum::<usize>(),
        "Measurement host written"
    );
    Ok((!host.images.is_empty() || !host.tables.is_empty()).then_some(host))
}

/// Whether `node` is `container` or one of its descendants.
fn within(index: &crate::source::SourceIndex, node: usize, container: usize) -> bool {
    let mut current = Some(node);
    while let Some(element) = current {
        if element == container {
            return true;
        }
        current = index.elements[element].parent;
    }
    false
}

/// `node`'s block ancestors as original shells around its whole subtree.
fn context(writer: &Writer<'_>, root: usize, node: usize) -> Result<String, &'static str> {
    let mut html = String::new();
    let path = writer.path(root, node)?;
    for &ancestor in &path {
        writer.open(ancestor, Shell::ids(true), &mut html);
    }
    let mut discarded: Vec<Piece> = Vec::new();
    writer.subtree(node, None, true, &mut html, &mut discarded)?;
    for &ancestor in path.iter().rev() {
        writer.close(ancestor, &mut html);
    }
    Ok(html)
}

/// Emit one original semantic subtree and its ancestor shells for bounded logical inspection.
/// This is diagnostic-only: no complete source document is mounted or materialized.
///
/// # Errors
/// Rejects an unknown element or inconsistent source ancestry.
#[cfg(all(debug_assertions, feature = "trace_logs"))]
#[tracing::instrument(skip_all)]
pub fn inspection_element(
    source: &IndexedHtml,
    node: usize,
    resources: &Resources<'_>,
) -> Result<String, &'static str> {
    let mut root = node;
    while let Some(parent) = source
        .index
        .elements
        .get(root)
        .ok_or("Unknown inspection element")?
        .parent
    {
        root = parent;
    }
    context(&Writer::new(source, resources), root, node)
}

fn table_host(writer: &Writer<'_>, root: usize, table: usize) -> Result<TableHost, &'static str> {
    let index = writer.index;
    let range = index.element_range(table).ok_or("Missing table range")?;
    let mut ancestors = Vec::new();
    for node in writer.path(root, table)?.into_iter().rev() {
        let element = &index.elements[node];
        let range = index.element_range(node).ok_or("Missing ancestor range")?;
        ancestors.push(Ancestor {
            element: node,
            first: range.start.atom,
            end: range.end.atom,
            split: crate::source::atomizable(&element.tag, &element.classes),
        });
    }
    Ok(TableHost {
        element: table,
        first: range.start.atom,
        end: range.end.atom,
        html: context(writer, root, table)?,
        ancestors,
        images: Vec::new(),
    })
}

fn image_host(
    writer: &Writer<'_>,
    root: usize,
    terminal: usize,
) -> Result<ImageHost, &'static str> {
    let index = writer.index;
    let block_image = index.elements[terminal]
        .classes
        .split_ascii_whitespace()
        .any(|class| class == "block-img");
    Ok(ImageHost {
        element: terminal,
        atom: index
            .element_range(terminal)
            .ok_or("Missing image range")?
            .start
            .atom,
        kind: if block_image { "block" } else { "inline" },
        html: context(writer, root, terminal)?,
    })
}

/// Write the same image/table contexts with all visible semantic ancestors.
/// Scroll keeps its actual appendix styling instead of the paged footer shell.
///
/// # Errors
/// Returns the same source-address validation errors as [`host`].
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn scroll_host(
    source: &IndexedHtml,
    scope: Scope,
    ordinal: u32,
    resources: &Resources<'_>,
) -> Result<Option<Host>, &'static str> {
    let Some(mut host) = host(source, scope, ordinal, resources)? else {
        return Ok(None);
    };
    let writer = Writer::new(source, resources);
    let mut path = Vec::new();
    let mut parent = source.index.elements[host.container].parent;
    while let Some(node) = parent {
        path.push(node);
        parent = source.index.elements[node].parent;
    }
    let mut prefix = String::new();
    let mut suffix = String::new();
    if matches!(scope, Scope::Note(_)) {
        prefix.push_str("<section class=\"notes\">");
    }
    for &node in path.iter().rev() {
        writer.open(node, Shell::ids(true), &mut prefix);
    }
    for &node in &path {
        writer.close(node, &mut suffix);
    }
    if matches!(scope, Scope::Note(_)) {
        suffix.push_str("</section>");
    }
    for html in host
        .images
        .iter_mut()
        .map(|image| &mut image.html)
        .chain(host.tables.iter_mut().map(|table| &mut table.html))
    {
        *html = format!("{prefix}{html}{suffix}");
    }
    // The complete semantic path already carries its author fragment scope.
    host.scope = None;
    Ok(Some(host))
}
