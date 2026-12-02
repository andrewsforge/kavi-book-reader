//! Fixed-layout `PDF` open outcome parsing.

use serde::Deserialize;

/// Classified `PDF` open error.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OpenErrorKind {
    /// The document requires a password.
    Encrypted,
    /// The document is invalid or corrupt.
    Corrupt,
    /// Any other open or first-render failure.
    Unknown,
}

/// Result of opening a fixed-layout `PDF` in the webview.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum OpenOutcome {
    /// The document was opened and basic metadata was read.
    Ok {
        /// Total page count reported by `pdf.js`.
        page_count: u32,
        /// Optional document title from `pdf.js` metadata.
        title: Option<String>,
        /// Optional document author from `pdf.js` metadata.
        author: Option<String>,
        /// Whether page one has a non-empty text layer.
        has_text: bool,
        /// Bridge document sequence bound to this open; later one-shot operations
        /// carry it so a replaced document reports cancellation, not failure.
        document_seq: u64,
    },
    /// The document failed to open.
    Err {
        /// Classified open failure.
        kind: OpenErrorKind,
    },
    /// Another open replaced this one before it completed.
    Cancelled,
}

/// Result of the first-page render of a freshly opened document.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RenderOutcome {
    /// The page is in the DOM with its raster, decoded image and text layer.
    Rendered {
        /// The page actually shown (clamped by the bridge).
        page: u32,
    },
    /// The document was replaced or the bridge refused the render.
    Cancelled,
    /// The renderer threw; the text is diagnostic only.
    Error(String),
}

#[derive(Deserialize)]
struct OpenReply {
    #[serde(default, rename = "pageCount")]
    page_count: u32,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    author: Option<String>,
    #[serde(default = "default_has_text", rename = "hasText")]
    has_text: bool,
    #[serde(default, rename = "documentSeq")]
    document_seq: u64,
    #[serde(default)]
    error: Option<String>,
    #[serde(default)]
    cancelled: bool,
}

#[derive(Deserialize)]
struct RenderReply {
    #[serde(default)]
    rendered: Option<u32>,
    #[serde(default)]
    cancelled: bool,
    #[serde(default)]
    error: Option<String>,
}

const fn default_has_text() -> bool {
    true
}

fn non_empty(value: Option<String>) -> Option<String> {
    value.and_then(|s| {
        let trimmed = s.trim();
        (!trimmed.is_empty()).then(|| trimmed.to_owned())
    })
}

fn parse_kind(kind: &str) -> OpenErrorKind {
    match kind.trim() {
        "encrypted" => OpenErrorKind::Encrypted,
        "corrupt" => OpenErrorKind::Corrupt,
        _ => OpenErrorKind::Unknown,
    }
}

/// Interpret the joined return value of `pdf_reader::bridge::open_script`.
///
/// A missing/undecodable value or a zero page count is an `Unknown` error: the
/// operation completed without producing a usable document.
#[must_use]
pub fn parse_open(value: serde_json::Value) -> OpenOutcome {
    let Ok(parsed) = serde_json::from_value::<OpenReply>(value) else {
        return OpenOutcome::Err {
            kind: OpenErrorKind::Unknown,
        };
    };
    if parsed.cancelled {
        return OpenOutcome::Cancelled;
    }
    if let Some(kind) = parsed.error {
        return OpenOutcome::Err {
            kind: parse_kind(&kind),
        };
    }
    if parsed.page_count == 0 {
        return OpenOutcome::Err {
            kind: OpenErrorKind::Unknown,
        };
    }
    OpenOutcome::Ok {
        page_count: parsed.page_count,
        title: non_empty(parsed.title),
        author: non_empty(parsed.author),
        has_text: parsed.has_text,
        document_seq: parsed.document_seq,
    }
}

/// Interpret the joined return value of `pdf_reader::bridge::first_render_script`.
#[must_use]
pub fn parse_render(value: serde_json::Value) -> RenderOutcome {
    let Ok(parsed) = serde_json::from_value::<RenderReply>(value) else {
        return RenderOutcome::Error("undecodable render reply".to_owned());
    };
    if parsed.cancelled {
        return RenderOutcome::Cancelled;
    }
    if let Some(error) = parsed.error {
        return RenderOutcome::Error(error);
    }
    parsed.rendered.map_or_else(
        || RenderOutcome::Error("render reply without a page".to_owned()),
        |page| RenderOutcome::Rendered { page },
    )
}

/// Return the i18n key for a classified `PDF` open error.
#[must_use]
pub const fn error_i18n_key(kind: OpenErrorKind) -> &'static str {
    match kind {
        OpenErrorKind::Encrypted => "error.pdf_encrypted",
        OpenErrorKind::Corrupt => "error.pdf_corrupt",
        OpenErrorKind::Unknown => "error.pdf_unknown",
    }
}
