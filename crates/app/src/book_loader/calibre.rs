//! Revalidated Calibre format selection and shared-payload parsing on the opening worker.

use super::{LoadedBook, PreparedBook};
use crate::library::backend::calibre::{
    download, error::Error, identity::Locator, metadata::Record,
};
use ebook_engine::{
    book::{Book, Format},
    container::CancelCheck,
};
use sha2::{Digest as _, Sha256};
use std::sync::Arc;
use tokio::sync::watch;

/// Current supported choices; metadata is retained only until selection or cancellation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choices {
    /// Current logical metadata, not stale routing information.
    pub record: Arc<Record>,
    /// Previously explicit choice; unavailable choices remain visible as unavailable.
    pub previous: Option<String>,
}

/// A selector is a normal intermediate result, not an opening failure.
pub enum Outcome {
    /// One boxed accepted payload keeps the selector-only outcome compact.
    Prepared(Box<PreparedBook>),
    /// A current metadata choice that has acquired no book bytes.
    Choose(Choices),
}

/// Resolve UUID metadata, download one representation and reuse the existing parser pipeline.
///
/// # Errors
/// Returns sanitized source, metadata, format and transfer errors.
/// Must run on the bounded opening worker, never on the UI executor.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub async fn prepare(
    path: &str,
    libraries: &[crate::settings::LibraryDef],
    cancelled: CancelCheck,
    progress: &watch::Sender<(u64, Option<u64>)>,
) -> Result<Outcome, Error> {
    let key = Locator::parse(path)?;
    let (mut session, record) = download::metadata(&key, libraries).await?;
    let mut supported = record
        .formats
        .iter()
        .filter(|format| format.supported && format.url.is_some());
    let first = supported.next().ok_or(Error::Unsupported)?;
    let multiple = supported.next().is_some();
    let previous = if key.uuid.is_some() {
        crate::history::calibre::selected(&key.logical)
    } else {
        None
    };
    let format = if let Some(format) = key.format.as_deref() {
        if !record
            .formats
            .iter()
            .any(|item| item.name == format && item.supported && item.url.is_some())
        {
            return Ok(Outcome::Choose(Choices {
                record: Arc::new(record),
                previous: Some(format.to_owned()),
            }));
        }
        format.to_owned()
    } else if multiple
        || previous
            .as_ref()
            .is_some_and(|previous| previous != &first.name)
    {
        return Ok(Outcome::Choose(Choices {
            record: Arc::new(record),
            previous,
        }));
    } else {
        first.name.clone()
    };
    let bytes = download::bytes(&mut session, &record, &format, progress).await?;
    if cancelled() {
        return Err(Error::SourceChanged);
    }
    let digest = format!("{:x}", Sha256::digest(&bytes));
    let size = bytes.len() as u64;
    let mtime = record
        .formats
        .iter()
        .find(|item| item.name == format)
        .and_then(|item| item.modified)
        .unwrap_or(0);
    // Session keys exist for live routing/UI only; all persistence adapters reject them.
    let document = format!("{}/format/{format}", key.logical);
    let mut book = parse(bytes, &format, document, mtime, cancelled, &digest);
    book.size = size;
    book.title.clone_from(&record.card.title);
    book.author.clone_from(&record.card.authors);
    let reading_digest = match book.content.as_ref() {
        Some(super::BookContent::Reflow(reflow)) => Some(format!(
            "{:x}",
            Sha256::digest(reflow.source.index.text.as_bytes())
        )),
        _ => None,
    };
    book.calibre = Some(crate::history::calibre::Entry {
        search: Some(record.search.cached()),
        card: record.card,
        format,
        digest,
        reading_digest,
    });
    Ok(Outcome::Prepared(Box::new(PreparedBook::from(book))))
}

fn parse(
    bytes: Arc<[u8]>,
    format: &str,
    path: String,
    mtime: u64,
    cancelled: CancelCheck,
    digest: &str,
) -> LoadedBook {
    if format == "pdf" {
        return if super::has_pdf_signature(&bytes) {
            super::loaded_from_pdf(bytes, Some(path), mtime)
        } else {
            super::error_book(Error::Compatibility.message())
        };
    }
    if super::has_pdf_signature(&bytes) {
        return super::error_book(Error::Compatibility.message());
    }
    if matches!(format, "txt" | "md" | "markdown") {
        let kind = if format == "txt" {
            Format::Txt
        } else {
            Format::Md
        };
        let size = bytes.len() as u64;
        return match Book::open(&bytes, kind) {
            Ok(book) if !cancelled() => {
                super::reflow::prepare(book, Some(path), mtime, size, digest)
            }
            _ => super::error_book(Error::Compatibility.message()),
        };
    }
    // Container detection and parsing share the existing one indexed ZIP reader.
    let mut book = super::loaded_from_shared(bytes, Some(path), mtime, cancelled, Some(digest));
    if let Some(super::BookContent::Reflow(reflow)) = &book.content {
        let matches = match format {
            "epub" => reflow.format == Format::Epub,
            "fb2" => matches!(reflow.format, Format::Fb2 | Format::Fb2Zip),
            "fb3" => reflow.format == Format::Fb3,
            "zip" => matches!(reflow.format, Format::Fb2Zip | Format::Epub | Format::Fb3),
            _ => false,
        };
        if !matches {
            book = super::error_book(Error::Compatibility.message());
        }
    }
    book
}
