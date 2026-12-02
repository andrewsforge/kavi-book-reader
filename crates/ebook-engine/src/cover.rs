//! Declared reading covers and library preview extraction.

mod reading;

pub use reading::prepare_for_reading;

use crate::dom::{Document, Image};

/// Book cover: by `meta.cover_href`, otherwise the first embedded image.
/// Returns `None` if the book has neither a cover nor any images.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
#[must_use]
pub fn cover_image(doc: &Document) -> Option<&Image> {
    if let Some(href) = &doc.meta.cover_href {
        if let Some(img) = doc.image(href) {
            return Some(img);
        }
    }
    doc.images.values().next()
}
