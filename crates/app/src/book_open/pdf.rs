//! Validate a Calibre PDF with the existing PDF.js worker before replacing the retained reader.

use crate::{
    book_loader::{self, PreparedBook},
    i18n::tr,
    pdf_reader,
};
use dioxus::prelude::*;
use serde::Deserialize;

struct Validation {
    owner: String,
    handed_off: bool,
}

impl Drop for Validation {
    fn drop(&mut self) {
        if !self.handed_off {
            let owner = serde_json::to_string(&self.owner).unwrap_or_default();
            document::eval(&format!("window.__kaviPdf?.cancelPrepare({owner});"));
        }
    }
}

#[derive(Deserialize)]
struct Reply {
    ok: bool,
    #[serde(default)]
    password: bool,
}

/// Validate one selected target raster without binding the active renderer or history.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
#[allow(
    clippy::future_not_send,
    reason = "The App-owned PDF.js Eval stays on the local UI executor"
)]
pub(super) async fn validate(prepared: &PreparedBook, generation: u64) -> Result<(), String> {
    let Some(book_loader::BookContent::Fixed(pdf)) = prepared.book.content.as_ref() else {
        return Ok(());
    };
    let path = prepared
        .book
        .path
        .as_deref()
        .ok_or_else(|| tr("error.pdf_unknown"))?;
    let id = format!("calibre-stage-{generation}");
    let _route = pdf_reader::source::stage(id.clone(), std::sync::Arc::clone(&pdf.bytes))?;
    let mut validation = Validation {
        owner: id.clone(),
        handed_off: false,
    };
    document::eval(pdf_reader::pdfjs_glue_js());
    let source = serde_json::to_string(&pdf_reader::source::url(&id))
        .map_err(|_| tr("error.pdf_unknown"))?;
    let destination = serde_json::to_string(&pdf_reader::source::url(
        &pdf_reader::source::cache_id(path),
    ))
    .map_err(|_| tr("error.pdf_unknown"))?;
    let owner = serde_json::to_string(&id).map_err(|_| tr("error.pdf_unknown"))?;
    let page = book_loader::restore_position(&prepared.book)
        .page
        .unwrap_or(1)
        .max(1);
    let reply = document::eval(&format!(
        "return await window.__kaviPdf.prepare({source},{destination},{owner},{page});"
    ))
    .join::<Reply>()
    .await
    .map_err(|_| tr("error.pdf_unknown"))?;
    if !reply.ok {
        return Err(tr(if reply.password {
            "error.pdf_encrypted"
        } else {
            "error.pdf_corrupt"
        }));
    }
    validation.handed_off = true;
    Ok(())
}
