//! Source-selected image contexts for the visible scroll document.

use crate::book_loader::ReflowBook;

/// Bounded next slice of native measurement hosts, not a second source index.
#[derive(serde::Serialize)]
pub struct Hosts {
    hosts: Vec<ebook_engine::html::measurement::Host>,
    next: Option<usize>,
}

/// Prepare image-bearing body/note blocks in source order on owned blocking work.
/// The 64-KiB output budget retains the existing indivisible-host exception.
///
/// # Errors
/// Rejects an invalid cursor or source/measurement address.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn hosts(book: &ReflowBook, from: usize) -> Result<Hosts, &'static str> {
    let index = &book.source.index;
    if from > index.images.len() {
        return Err("Invalid scroll host cursor");
    }
    let resources = ebook_engine::html::subtree::Resources {
        url: &|href| book.resources.url(href),
        fit: &|_| None,
    };
    let mut hosts = Vec::new();
    let mut cursor = from;
    let mut bytes = 0;
    while let Some(image) = index.images.get(cursor) {
        let block = &index.blocks[image.block];
        if let Some(host) = ebook_engine::html::measurement::scroll_host(
            &book.source,
            block.scope,
            block.ordinal,
            &resources,
        )? {
            bytes += host
                .images
                .iter()
                .map(|image| image.html.len())
                .chain(host.tables.iter().map(|table| table.html.len()))
                .sum::<usize>();
            hosts.push(host);
        }
        let block = image.block;
        cursor += index.images[cursor..].partition_point(|next| next.block == block);
        if bytes >= 65_536 || hosts.len() >= 32 {
            break;
        }
    }
    Ok(Hosts {
        hosts,
        next: (cursor < index.images.len()).then_some(cursor),
    })
}
