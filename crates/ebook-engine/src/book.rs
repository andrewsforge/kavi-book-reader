//! High-level facade: open a book of any supported format into the shared
//! [`Document`] model (analogous to `lvdocview` in crengine — the application's entry point).
//!
//! From there the document is passed to [`crate::layout`] -> [`crate::paginate`] ->
//! [`crate::render`].

use std::sync::Arc;

use crate::container::{CancelCheck, Container};
use crate::dom::Document;
use crate::encoding;
use crate::formats::{epub, fb2, fb3, md, txt};

/// Supported formats.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Fb2,
    /// FB2 compressed into a zip container (`*.fb2.zip` — a classic of online libraries).
    Fb2Zip,
    Fb3,
    Epub,
    Txt,
    Md,
}

impl Format {
    /// Format by file extension (with or without a leading dot, case-insensitive).
    #[must_use]
    pub fn from_extension(ext: &str) -> Option<Self> {
        match ext.trim_start_matches('.').to_ascii_lowercase().as_str() {
            "fb2" => Some(Self::Fb2),
            // *.fb2.zip: extension() sees only "zip" — refined by content detection.
            "zip" => Some(Self::Fb2Zip),
            "fb3" => Some(Self::Fb3),
            "epub" => Some(Self::Epub),
            "txt" => Some(Self::Txt),
            "md" | "markdown" => Some(Self::Md),
            _ => None,
        }
    }

    /// Rough format detection by signature and indexed ZIP member names, without inflation.
    #[must_use]
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn detect(bytes: &[u8]) -> Option<Self> {
        if bytes.starts_with(b"PK") {
            return Self::from_container(&Container::open(bytes).ok()?);
        }
        let head = String::from_utf8_lossy(&bytes[..bytes.len().min(512)]);
        if head.contains("<FictionBook") {
            return Some(Self::Fb2);
        }
        None
    }

    fn from_container(container: &Container) -> Option<Self> {
        if container.contains("META-INF/container.xml") {
            Some(Self::Epub)
        } else if container.names().any(|name| name.starts_with("fb3/")) {
            Some(Self::Fb3)
        } else if container
            .names()
            .any(|name| name.to_ascii_lowercase().ends_with(".fb2"))
        {
            Some(Self::Fb2Zip)
        } else {
            None
        }
    }
}

/// A format, archive, or opening-ownership failure.
#[derive(Debug)]
pub enum OpenError {
    /// ZIP metadata or member bytes could not be read.
    Zip(zip::result::ZipError),
    /// The captured opening was cancelled before or after a parser boundary.
    Cancelled,
    Xml(roxmltree::Error),
    Epub(epub::EpubError),
    Fb3(fb3::Fb3Error),
    UnknownFormat,
}

impl std::fmt::Display for OpenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Zip(e) => write!(f, "zip: {e}"),
            Self::Cancelled => f.write_str("book opening cancelled"),
            Self::Xml(e) => write!(f, "xml: {e}"),
            Self::Epub(e) => write!(f, "epub: {e}"),
            Self::Fb3(e) => write!(f, "fb3: {e}"),
            Self::UnknownFormat => write!(f, "unrecognized format"),
        }
    }
}
impl std::error::Error for OpenError {}
impl From<zip::result::ZipError> for OpenError {
    fn from(error: zip::result::ZipError) -> Self {
        Self::Zip(error)
    }
}
impl From<std::io::Error> for OpenError {
    fn from(error: std::io::Error) -> Self {
        Self::Zip(error.into())
    }
}
impl From<roxmltree::Error> for OpenError {
    fn from(e: roxmltree::Error) -> Self {
        Self::Xml(e)
    }
}
impl From<epub::EpubError> for OpenError {
    fn from(e: epub::EpubError) -> Self {
        Self::Epub(e)
    }
}
impl From<fb3::Fb3Error> for OpenError {
    fn from(e: fb3::Fb3Error) -> Self {
        Self::Fb3(e)
    }
}

/// Parse a book of the given format into a [`Document`].
///
/// # Errors
///
/// Returns an error if the selected format could not be parsed.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip(bytes))
)]
pub fn open(bytes: &[u8], format: Format) -> Result<Document, OpenError> {
    Ok(match format {
        Format::Fb2 => fb2::parse(bytes)?,
        Format::Fb2Zip | Format::Fb3 | Format::Epub => {
            open_container(&Container::open(bytes)?, format)?
        }
        Format::Txt => txt::parse(bytes),
        Format::Md => {
            let (s, _) = encoding::decode(bytes);
            md::parse(&s)
        }
    })
}

/// Parse a book, detecting the format from its content.
///
/// # Errors
///
/// Returns an error if the format is not recognized or the document could not be parsed.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn open_detect(bytes: &[u8]) -> Result<Document, OpenError> {
    Ok(Book::open_detect(bytes)?.document)
}

fn open_container(container: &Container, format: Format) -> Result<Document, OpenError> {
    let document = match format {
        Format::Fb2Zip => {
            container.check_cancelled()?;
            let name = container
                .names()
                .find(|name| name.to_ascii_lowercase().ends_with(".fb2"))
                .ok_or(OpenError::UnknownFormat)?;
            let bytes = container.read(name)?.ok_or(OpenError::UnknownFormat)?;
            let document = fb2::parse(bytes)?;
            container.check_cancelled()?;
            document
        }
        Format::Fb3 => fb3::parse_container(container)?,
        Format::Epub => epub::parse_container(container)?,
        _ => return Err(OpenError::UnknownFormat),
    };
    Ok(document)
}

/// Quick metadata from the START of the file without a full parse.
///
/// For streaming scans of online libraries, where downloading a whole book just for
/// its title/author is too expensive. Bare FB2 is supported (the description sits at
/// the start of the document); container formats (`*.zip`/EPUB/FB3) keep their metadata
/// at the end of the archive and return `None` here. The cover is not extracted (it is
/// at the tail of an FB2, see [`cover_from_tail`]).
#[must_use]
pub fn head_meta(head: &[u8], format: Format) -> Option<crate::dom::Metadata> {
    match format {
        Format::Fb2 => fb2::head_meta(head),
        _ => None,
    }
}

/// Cover from the TAIL of the file without a full read — the 3rd pass of a streaming scan.
///
/// `cover_href` comes from [`head_meta`] (`Metadata.cover_href`, in `#id` form);
/// the `<binary>` image itself sits at the end of an FB2, so it is searched for in the
/// supplied tail. Returns `None` if the cover did not fall within the tail (a larger one
/// is needed) or the format is not FB2. Only bare FB2 is supported.
#[must_use]
pub fn cover_from_tail(tail: &[u8], cover_href: &str, format: Format) -> Option<crate::dom::Image> {
    match format {
        Format::Fb2 => {
            let id = cover_href.strip_prefix('#').unwrap_or(cover_href);
            fb2::binary_by_id(tail, id)
        }
        _ => None,
    }
}

/// An opened book: the document model + the source format.
pub struct Book {
    pub document: Document,
    pub format: Format,
}

impl Book {
    /// Open a book in a format known in advance.
    ///
    /// # Errors
    ///
    /// Returns an error if the document could not be parsed.
    pub fn open(bytes: &[u8], format: Format) -> Result<Self, OpenError> {
        Ok(Self {
            document: open(bytes, format)?,
            format,
        })
    }

    /// Open a book with automatic format detection.
    ///
    /// # Errors
    ///
    /// Returns an error if the format is not recognized or the document could not be parsed.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn open_detect(bytes: &[u8]) -> Result<Self, OpenError> {
        if bytes.starts_with(b"PK") {
            return Self::from_container(Container::open(bytes)?);
        }
        let format = Format::detect(bytes).ok_or(OpenError::UnknownFormat)?;
        Self::open(bytes, format)
    }

    /// Detect and parse shared input, reusing one indexed ZIP reader.
    /// Cancellation is checked at ZIP chunks and parser boundaries, not inside XML parsing.
    /// Non-ZIP input is checked only before and after the complete parse.
    ///
    /// # Errors
    /// Returns the detected format's error, a ZIP read error, or cancellation.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn open_detect_shared(
        bytes: Arc<[u8]>,
        cancelled: Option<CancelCheck>,
    ) -> Result<Self, OpenError> {
        if cancelled.as_ref().is_some_and(|cancelled| cancelled()) {
            return Err(OpenError::Cancelled);
        }
        let result = if bytes.starts_with(b"PK") {
            Container::open_shared(bytes, cancelled.clone())
                .map_err(OpenError::from)
                .and_then(Self::from_container)
        } else {
            Self::open_detect(&bytes)
        };
        let stopped = cancelled.as_ref().is_some_and(|cancelled| cancelled());
        drop(cancelled);
        if stopped {
            Err(OpenError::Cancelled)
        } else {
            result
        }
    }

    fn from_container(container: Container) -> Result<Self, OpenError> {
        let format = Format::from_container(&container).ok_or(OpenError::UnknownFormat)?;
        let document = open_container(&container, format)?;
        drop(container);
        Ok(Self { document, format })
    }

    #[must_use]
    pub fn title(&self) -> Option<&str> {
        self.document.meta.title.as_deref()
    }

    #[must_use]
    pub fn authors(&self) -> String {
        self.document
            .meta
            .authors
            .iter()
            .map(crate::dom::Author::display_name)
            .collect::<Vec<_>>()
            .join(", ")
    }
}
