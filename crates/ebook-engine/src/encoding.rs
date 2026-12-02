//! Detecting and decoding the source file's encoding.
//!
//! FB2/XML declare their encoding in the `<?xml ... encoding="..."?>` prolog.
//! Old Russian books are often in windows-1251, newer ones in UTF-8.

use encoding_rs::{Encoding, UTF_8};

/// Decode the document's raw bytes into a string.
///
/// The encoding is resolved by priority: BOM -> declaration in the XML prolog ->
/// UTF-8 by default. Returns the decoded text and the encoding that was used.
#[must_use]
pub fn decode(bytes: &[u8]) -> (String, &'static Encoding) {
    let enc = detect(bytes);
    let (text, _, _) = enc.decode(bytes);
    (text.into_owned(), enc)
}

/// Detect the encoding: BOM, then the XML declaration, otherwise UTF-8.
#[must_use]
pub fn detect(bytes: &[u8]) -> &'static Encoding {
    if let Some((enc, _bom_len)) = Encoding::for_bom(bytes) {
        return enc;
    }
    if let Some(label) = xml_declared_encoding(bytes) {
        if let Some(enc) = Encoding::for_label(label.as_bytes()) {
            return enc;
        }
    }
    UTF_8
}

/// Extract the value of `encoding="..."` from the `<?xml ...?>` prolog.
///
/// The prolog sits at the start of the file and is written in an ASCII-compatible
/// form, so it can be read before the encoding of the whole document is known.
fn xml_declared_encoding(bytes: &[u8]) -> Option<String> {
    let head_len = bytes.len().min(1024);
    let text = String::from_utf8_lossy(&bytes[..head_len]);

    let decl_end = text.find("?>")?;
    let decl = &text[..decl_end];
    let after_key = &decl[decl.find("encoding")? + "encoding".len()..];

    let after_eq = after_key.trim_start().strip_prefix('=')?.trim_start();
    let quote = after_eq.chars().next()?;
    if quote != '"' && quote != '\'' {
        return None;
    }
    let rest = &after_eq[1..];
    let end = rest.find(quote)?;
    Some(rest[..end].to_string())
}
