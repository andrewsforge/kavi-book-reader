//! Embedded `pdf.js` asset responses for the webview.

use std::path::{Component, Path};

static PDFJS_DIR: include_dir::Dir<'_> =
    include_dir::include_dir!("$CARGO_MANIFEST_DIR/assets/pdfjs");

const PDFJS_PREFIX: &str = "/kavi-pdfjs/";

/// Borrow an already embedded Liberation face without duplicating its binary.
#[must_use]
#[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument)]
pub fn standard_font(filename: &str) -> Option<&'static [u8]> {
    if !matches!(
        filename,
        "LiberationSans-Regular.ttf"
            | "LiberationSans-Bold.ttf"
            | "LiberationSans-Italic.ttf"
            | "LiberationSans-BoldItalic.ttf"
    ) {
        return None;
    }
    PDFJS_DIR
        .get_file(format!("standard_fonts/{filename}"))
        .map(include_dir::File::contents)
}

/// Return the MIME type and bytes for a `/kavi-pdfjs/...` asset URL.
///
/// The assets are embedded into the application binary from
/// `crates/app/assets/pdfjs`, so Android does not need loose runtime files for
/// the `pdf.js` display module, worker, `CMaps`, or standard fonts.
#[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument)]
#[must_use]
pub fn pdfjs_asset_response(uri_path: &str) -> Option<(&'static str, Vec<u8>)> {
    let relative = uri_path.strip_prefix(PDFJS_PREFIX)?;
    if !is_safe_relative_path(relative) {
        return None;
    }
    let file = PDFJS_DIR.get_file(relative)?;
    Some((mime_for_path(relative), file.contents().to_vec()))
}

fn is_safe_relative_path(relative: &str) -> bool {
    !relative.is_empty()
        && Path::new(relative)
            .components()
            .all(|component| matches!(component, Component::Normal(_)))
}

fn mime_for_path(path: &str) -> &'static str {
    let ext = Path::new(path)
        .extension()
        .and_then(std::ffi::OsStr::to_str)
        .map(str::to_ascii_lowercase);
    match ext.as_deref() {
        Some("mjs") => "text/javascript",
        Some("bcmap" | "pfb") => "application/octet-stream",
        Some("ttf") => "font/ttf",
        Some("otf") => "font/otf",
        _ => "text/plain",
    }
}
