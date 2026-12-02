//! Plain text (TXT) → [`Document`].
//!
//! The encoding is detected automatically (UTF-8 by default; a heuristic for
//! cp1251 without a BOM/declaration is TODO). Paragraphs are separated by blank
//! lines, and soft line breaks within a paragraph are joined with a space.

use crate::dom::{Block, Document, Inline};
use crate::encoding;

#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn parse(bytes: &[u8]) -> Document {
    let (text, _enc) = encoding::decode(bytes);
    let text = text.replace("\r\n", "\n").replace('\r', "\n");

    let mut doc = Document::default();
    for chunk in text.split("\n\n") {
        let para = chunk.trim();
        if para.is_empty() {
            continue;
        }
        let joined = para
            .split('\n')
            .map(str::trim)
            .collect::<Vec<_>>()
            .join(" ");
        doc.body.push(Block::Paragraph(vec![Inline::Text(joined)]));
    }
    doc
}
