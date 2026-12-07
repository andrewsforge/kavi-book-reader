//! Immutable reflow payload preparation, performed once for each opened source.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};

use ebook_engine::{book::Book, dom::TocEntry, html};

use super::{BookContent, LoadedBook};
use crate::i18n::tr;

static NEXT_SOURCE_ID: AtomicU64 = AtomicU64::new(1);

/// Shared reflow content. Cloning a loaded book clones its Arc, not these buffers.
pub struct ReflowBook {
    /// Exact input and prepared image/cover identity, independent of process-local URLs.
    pub layout_digest: String,
    /// Format selected by the existing book opener, including archive contents.
    pub format: ebook_engine::book::Format,
    /// Process-local identity stamped in a non-rendered source comment.
    pub source_id: u64,
    /// Sanitized and scoped author CSS for the `WebView`.
    pub book_css: String,
    /// Transitional semantic HTML and native coordinates, generated together once.
    pub source: html::IndexedHtml,
    /// Shared table of contents for the drawer and native readers.
    pub toc: Arc<[TocEntry]>,
    /// Shared document model for native layout.
    pub doc: Arc<ebook_engine::dom::Document>,
    /// Original-byte routes and lazy header metadata for this source.
    pub resources: Arc<crate::reflow_resources::Resources>,
    scroll_html: OnceLock<Arc<str>>,
    scroll_requested: AtomicBool,
    scroll_cancelled: AtomicBool,
}

impl ReflowBook {
    /// Borrow the already materialized semantic scroll document, without initiating work.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    #[must_use]
    pub fn cached_scroll_html(&self) -> Option<&Arc<str>> {
        self.scroll_html.get()
    }

    /// Claim one first-scroll preparation; mode changes cannot duplicate the running job.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    #[must_use]
    pub(crate) fn claim_scroll_html(&self) -> bool {
        self.scroll_requested
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    }

    /// Release a failed preparation so an explicit subsequent transition can retry.
    pub(crate) fn release_scroll_html(&self) {
        self.scroll_requested.store(false, Ordering::Release);
    }

    /// Invalidate unaccepted materialization when the loaded source is replaced or unmounted.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(crate) fn cancel_scroll_html(&self) {
        self.scroll_cancelled.store(true, Ordering::Release);
    }

    /// Check source cancellation before waiting for or occupying a preparation slot.
    #[must_use]
    pub(crate) fn scroll_cancelled(&self) -> bool {
        self.scroll_cancelled.load(Ordering::Acquire)
    }

    /// Materialize once on the existing bounded preparation worker, never on the UI thread.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    #[must_use]
    pub(crate) fn prepare_scroll_html(&self) -> Option<Arc<str>> {
        if self.scroll_cancelled() {
            return None;
        }
        if let Some(html) = self.scroll_html.get() {
            return Some(Arc::clone(html));
        }
        #[cfg(feature = "perf_metrics")]
        let started = std::time::Instant::now();
        let marker = format!("<!--kavi-source:{}-->", self.source_id);
        let body = html::try_mapped_with_image_urls(
            &self.doc,
            &|href| self.resources.url(href),
            &marker,
            &|| self.scroll_cancelled(),
        )?;
        let value: Arc<str> = body.into();
        if self.scroll_cancelled() {
            return None;
        }
        let inserted = self.scroll_html.set(Arc::clone(&value)).is_ok();
        #[cfg(feature = "perf_metrics")]
        if inserted {
            crate::perf_metrics::record(crate::perf_metrics::Event::ScrollMaterialized {
                source: self.source_id,
                html_bytes: value.len(),
                duration_us: started.elapsed().as_micros(),
            });
        }
        if !inserted {
            return self.scroll_html.get().map(Arc::clone);
        }
        Some(value)
    }
}

/// Bind normalized image roles as well as file bytes: ambiguous author metadata
/// can select a different reading cover even when the acquired bytes are identical.
fn layout_digest(
    input: &str,
    source: &html::IndexedHtml,
    doc: &ebook_engine::dom::Document,
) -> String {
    use sha2::{Digest as _, Sha256};
    let mut digest = Sha256::new();
    digest.update(input.as_bytes());
    let mut field = |value: &[u8]| {
        digest.update(value.len().to_le_bytes());
        digest.update(value);
    };
    field(
        doc.meta
            .cover_href
            .as_deref()
            .unwrap_or_default()
            .as_bytes(),
    );
    for image in &source.index.images {
        field(&image.block.to_le_bytes());
        field(&image.element.to_le_bytes());
        field(image.href.as_bytes());
        field(
            source
                .index
                .elements
                .get(image.element)
                .map_or(&[][..], |element| element.classes.as_bytes()),
        );
        if let Some(resource) = doc.image(&image.href) {
            field(&[1]);
            field(&resource.data.len().to_le_bytes());
            field(resource.media_type.as_bytes());
        } else {
            field(&[0]);
        }
    }
    format!("{:x}", digest.finalize())
}

/// Normalize the existing document and allocate its immutable publication payload.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) fn prepare(
    mut book: Book,
    path: Option<String>,
    mtime: u64,
    size: u64,
    content_digest: &str,
) -> LoadedBook {
    #[cfg(any(
        feature = "perf_metrics",
        all(debug_assertions, feature = "trace_logs")
    ))]
    let started = std::time::Instant::now();
    // Sanitize once so HTML and native layout use the same admitted CSS subset.
    // Removing display:none before both consumers keeps their block numbering aligned.
    let mut removed = Vec::new();
    for (_, css) in &mut book.document.stylesheets {
        *css = ebook_engine::style::cascade::sanitize_css(css, &mut removed);
    }
    #[cfg(all(debug_assertions, feature = "trace_logs"))]
    if !removed.is_empty() {
        tracing::trace!(removed = removed.len(), first = %removed[0], "css sanitized");
    }
    let _ = &removed;
    // Lengths are nominal here: display does not depend on them.
    ebook_engine::linebreak::strip_display_none(&mut book.document, 18.0, 29.16, 700.0);
    ebook_engine::cover::prepare_for_reading(&mut book.document);
    let source_id = NEXT_SOURCE_ID.fetch_add(1, Ordering::Relaxed);
    // .frag-N matches the fragment section emitted by html.rs, isolating chapter styles.
    let book_css = book
        .document
        .stylesheets
        .iter()
        .map(|(frag, css)| ebook_engine::style::cascade::scope_css(css, &format!("frag-{frag}")))
        .collect::<Vec<_>>()
        .join("\n");
    let title = book
        .title()
        .map_or_else(|| tr("common.untitled"), str::to_owned);
    let author = book
        .document
        .meta
        .authors
        .iter()
        .map(ebook_engine::dom::Author::display_name)
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(", ");
    let toc = book.document.toc.clone().into();
    let doc = Arc::new(book.document);
    let resources = Arc::new(crate::reflow_resources::Resources::new(
        source_id,
        Arc::clone(&doc),
    ));
    let source = html::index_only(&doc);
    let reflow = Arc::new(ReflowBook {
        layout_digest: layout_digest(content_digest, &source, &doc),
        format: book.format,
        source_id,
        book_css,
        toc,
        doc,
        source,
        resources,
        scroll_html: OnceLock::new(),
        scroll_requested: AtomicBool::new(false),
        scroll_cancelled: AtomicBool::new(false),
    });
    #[cfg(feature = "perf_metrics")]
    crate::perf_metrics::record(crate::perf_metrics::Event::SourcePrepared {
        source: source_id,
        html_bytes: reflow.source.html.len(),
        nodes: reflow.source.index.elements.len(),
        duration_us: started.elapsed().as_micros(),
    });
    #[cfg(all(debug_assertions, feature = "trace_logs"))]
    tracing::debug!(
        source_id,
        payload = ?Arc::as_ptr(&reflow),
        html_bytes = reflow.source.html.len(),
        html_capacity = reflow.source.html.capacity(),
        source_blocks = reflow.source.index.blocks.len(),
        source_atomized_blocks = reflow.source.index.atomized_blocks(),
        source_text_bytes = reflow.source.index.text.len(),
        css_bytes = reflow.book_css.len(),
        css_capacity = reflow.book_css.capacity(),
        toc_entries = reflow.toc.len(),
        toc_text_bytes = reflow.toc.iter().map(|entry| entry.title.len() + entry.href.len()).sum::<usize>(),
        elapsed_us = started.elapsed().as_micros(),
        "Book prepared"
    );
    LoadedBook {
        path,
        calibre: None,
        title,
        author,
        content: Some(BookContent::Reflow(reflow)),
        mtime,
        size,
        error: None,
    }
}
