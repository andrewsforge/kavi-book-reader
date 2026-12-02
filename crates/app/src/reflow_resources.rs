//! Source-owned image routes and immutable, lazily inspected image headers.

pub mod tables;
pub mod transport;

use std::io::Cursor;
use std::sync::{Arc, Mutex, OnceLock, Weak};

use ebook_engine::dom::Document;
use image::metadata::Orientation::{Rotate270, Rotate270FlipH, Rotate90, Rotate90FlipH};
use image::ImageDecoder as _;

/// Invalid source/resource input.
#[derive(Debug, Clone, Copy)]
pub enum Error {
    /// The opaque resource identifier is outside the captured source.
    Resource,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Resource => "Unknown image resource",
        })
    }
}
impl std::error::Error for Error {}

static CURRENT: Mutex<Weak<crate::book_loader::ReflowBook>> = Mutex::new(Weak::new());

/// Metadata for one original byte resource; occurrences retain their own geometry.
struct Image {
    key: String,
    dimensions: OnceLock<Option<[u32; 2]>>,
}

/// Resource identifiers are scoped to this owner and never encode file paths.
pub struct Resources {
    source: u64,
    doc: Arc<Document>,
    images: Vec<Image>,
}

impl Resources {
    /// Retain the existing document without copying image bytes or decoding pixels.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn new(source: u64, doc: Arc<Document>) -> Self {
        let mut images = Vec::with_capacity(doc.images.len());
        for key in doc.images.keys() {
            images.push(Image {
                key: key.clone(),
                dimensions: OnceLock::new(),
            });
        }
        Self {
            source,
            doc,
            images,
        }
    }

    /// Resolve a document link to the same original resource for every occurrence.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn url(&self, href: &str) -> Option<String> {
        let id = self
            .images
            .binary_search_by(|image| image.key.as_str().cmp(href.trim_start_matches('#')))
            .ok()?;
        Some(format!("/kavi-image/{}/{id}", self.source))
    }

    /// Read one encountered resource header on a blocking worker.
    ///
    /// Unsupported or malformed headers remain cached as an explicit browser demand.
    ///
    /// # Errors
    /// Returns an error for an identifier outside this source.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn dimensions(&self, id: usize) -> Result<Option<[u32; 2]>, Error> {
        let record = self.images.get(id).ok_or(Error::Resource)?;
        Ok(*record.dimensions.get_or_init(|| {
            let image = self.doc.images.get(&record.key)?;
            let reader = image::ImageReader::new(Cursor::new(&image.data))
                .with_guessed_format()
                .ok()?;
            let mut decoder = reader.into_decoder().ok()?;
            let (mut width, mut height) = decoder.dimensions();
            if matches!(
                decoder.orientation().ok()?,
                Rotate90 | Rotate270 | Rotate90FlipH | Rotate270FlipH
            ) {
                std::mem::swap(&mut width, &mut height);
            }
            let dimensions = (width > 0 && height > 0).then_some([width, height]);
            #[cfg(all(debug_assertions, feature = "trace_logs"))]
            tracing::trace!(
                source = self.source,
                id,
                ?dimensions,
                "Image intrinsic header"
            );
            dimensions
        }))
    }

    fn bytes(&self, id: usize) -> Option<(String, Vec<u8>)> {
        let image = self.doc.images.get(&self.images.get(id)?.key)?;
        let mime = image::guess_format(&image.data).map_or_else(
            |_| match image.media_type.trim().to_ascii_lowercase().as_str() {
                "image/png" | "image/apng" => Some("image/png"),
                "image/jpeg" | "image/jpg" => Some("image/jpeg"),
                "image/gif" => Some("image/gif"),
                "image/webp" => Some("image/webp"),
                "image/bmp" | "image/x-ms-bmp" => Some("image/bmp"),
                "image/svg+xml" => Some("image/svg+xml"),
                "image/avif" => Some("image/avif"),
                "image/tiff" => Some("image/tiff"),
                "image/x-icon" | "image/vnd.microsoft.icon" => Some("image/x-icon"),
                _ => None,
            },
            |format| Some(format.to_mime_type()),
        )?;
        #[cfg(all(debug_assertions, feature = "trace_logs"))]
        tracing::trace!(
            source = self.source,
            id,
            bytes = image.data.len(),
            "Image resource served"
        );
        // Wry owns the response buffer after the source registration is replaced.
        Some((mime.to_owned(), image.data.clone()))
    }
}

/// Bind only an accepted source before publishing its reader HTML; None revokes it.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn bind(source: Option<&Arc<crate::book_loader::ReflowBook>>) {
    let mut current = CURRENT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    *current = source.map_or_else(Weak::new, Arc::downgrade);
}

/// Capture the matching source while holding only a short synchronous route lock.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn capture(source: u64) -> Option<Arc<Resources>> {
    capture_book(source).map(|book| Arc::clone(&book.resources))
}

/// Capture the same accepted source index for native resource layout.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn capture_book(source: u64) -> Option<Arc<crate::book_loader::ReflowBook>> {
    let owner = CURRENT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .upgrade()?;
    (owner.source_id == source).then_some(owner)
}

/// Serve a canonical opaque URL; unregistered owners and invalid identifiers fail closed.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn response(path: &str) -> Option<(String, Vec<u8>)> {
    let (source, id) = path.strip_prefix("/kavi-image/")?.split_once('/')?;
    let source_id = source.parse::<u64>().ok()?;
    let resource_id = id.parse::<usize>().ok()?;
    if source_id.to_string() != source || resource_id.to_string() != id {
        return None;
    }
    capture(source_id)?.bytes(resource_id)
}
