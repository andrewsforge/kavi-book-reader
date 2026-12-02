//! Library PDF enrichment bridge powered by the vendored `pdf.js` build.
#![allow(dead_code)]

use std::sync::Arc;
use std::time::Duration;

use dioxus::prelude::*;
use serde::Deserialize;

use super::source;

/// Hard upper bound on one enrichment: if pdf.js import / getDocument / render
/// hangs or the eval never replies, return `None` instead of stalling the
/// (serial) enrichment queue forever.
const ENRICH_TIMEOUT: Duration = Duration::from_secs(25);

/// JavaScript bridge for library-only PDF metadata and thumbnail extraction.
///
/// The bridge uses its own `window.__kaviPdfLib` namespace and never writes to
/// the reader globals used by an opened fixed-layout document.
pub const LIB_ENRICH_JS: &str = r"
(function(){
  if (window.__kaviPdfLib && window.__kaviPdfLib.enrich) {
    return;
  }

  // Android WebView runs document::eval as CORS-cross-origin with an about:blank
  // base, so a path-absolute import() / fetch fails to resolve. Qualify every URL
  // with the page origin (same as the bare path on desktop, resolvable anywhere).
  const KAVI_ORIGIN = (window.location && window.location.origin && window.location.origin !== 'null') ? window.location.origin : '';
  function kaviAbsUrl(p) { return (typeof p === 'string' && p.charAt(0) === '/') ? (KAVI_ORIGIN + p) : p; }
  const KAVI_PDFJS_URL = KAVI_ORIGIN + '/kavi-pdfjs/pdf.mjs';
  const KAVI_PDFJS_WORKER_URL = KAVI_ORIGIN + '/kavi-pdfjs/pdf.worker.mjs';
  const KAVI_PDFJS_CMAP_URL = KAVI_ORIGIN + '/kavi-pdfjs/cmaps/';
  const KAVI_PDFJS_STANDARD_FONT_URL = KAVI_ORIGIN + '/kavi-pdfjs/standard_fonts/';
  const KAVI_LIB_THUMB_WIDTH = 220;
  const KAVI_LIB_MAX_DPR = 2;
  const KAVI_LIB_MAX_PIXELS = 1500000;
  let pdfjsPromise = null;

  function emptyResult() {
    return { title: null, author: null, cover: null };
  }

  async function pdfjsLib() {
    if (!pdfjsPromise) {
      pdfjsPromise = import(KAVI_PDFJS_URL).then(function(lib) {
        lib.GlobalWorkerOptions.workerSrc = KAVI_PDFJS_WORKER_URL;
        return lib;
      });
    }
    return pdfjsPromise;
  }

  function cleanText(value) {
    var text = String(value || '').trim();
    return text ? text : null;
  }

  async function readMetadata(doc) {
    try {
      var meta = await doc.getMetadata();
      var info = meta && meta.info ? meta.info : {};
      return {
        title: cleanText(info.Title),
        author: cleanText(info.Author)
      };
    } catch (_) {
      return { title: null, author: null };
    }
  }

  function thumbnailDpr(cssWidth, cssHeight) {
    var base = Math.min(window.devicePixelRatio || 1, KAVI_LIB_MAX_DPR);
    var cssPixels = Math.max(1, cssWidth * cssHeight);
    var pixelLimit = Math.sqrt(KAVI_LIB_MAX_PIXELS / cssPixels);
    return Math.max(0.25, Math.min(base, pixelLimit));
  }

  async function renderCover(doc) {
    var page = await doc.getPage(1);
    var baseViewport = page.getViewport({ scale: 1 });
    var cssScale = KAVI_LIB_THUMB_WIDTH / Math.max(1, baseViewport.width);
    var cssWidth = Math.max(1, Math.round(baseViewport.width * cssScale));
    var cssHeight = Math.max(1, Math.round(baseViewport.height * cssScale));
    var dpr = thumbnailDpr(cssWidth, cssHeight);
    var scale = cssScale * dpr;
    var viewport = page.getViewport({ scale: scale });
    // Hard pixel cap: even a degenerate page (extreme aspect / huge dimensions,
    // where the dpr floor would otherwise win) never allocates a canvas larger
    // than KAVI_LIB_MAX_PIXELS.
    var pixels = Math.max(1, viewport.width * viewport.height);
    if (pixels > KAVI_LIB_MAX_PIXELS) {
      scale *= Math.sqrt(KAVI_LIB_MAX_PIXELS / pixels);
      viewport = page.getViewport({ scale: scale });
    }
    var canvas = document.createElement('canvas');
    canvas.width = Math.max(1, Math.floor(viewport.width));
    canvas.height = Math.max(1, Math.floor(viewport.height));
    var ctx = canvas.getContext('2d', { alpha: false });
    if (!ctx) {
      return null;
    }
    await page.render({
      canvasContext: ctx,
      viewport: viewport,
      background: '#ffffff'
    }).promise;
    try {
      return canvas.toDataURL('image/jpeg', 0.82);
    } catch (_) {
      return null;
    }
  }

  async function destroyDoc(doc) {
    if (!doc) {
      return;
    }
    try {
      await doc.destroy();
    } catch (_) {
      try {
        doc.cleanup();
      } catch (_) {}
    }
  }

  async function enrichResult(url) {
    var doc = null;
    try {
      var lib = await pdfjsLib();
      var loadingTask = lib.getDocument({
        url: kaviAbsUrl(url),
        cMapUrl: KAVI_PDFJS_CMAP_URL,
        cMapPacked: true,
        standardFontDataUrl: KAVI_PDFJS_STANDARD_FONT_URL
      });
      doc = await loadingTask.promise;
      var meta = await readMetadata(doc);
      var cover = await renderCover(doc);
      return { title: meta.title, author: meta.author, cover: cover };
    } catch (_) {
      return emptyResult();
    } finally {
      await destroyDoc(doc);
    }
  }

  window.__kaviPdfLib = window.__kaviPdfLib || {};
  // RETURNS the result; the per-call eval below sends it via ITS OWN dioxus.send.
  // (The bridge is installed once, so a captured `dioxus` would belong to the FIRST
  // caller's eval channel — every later enrichment would post to a closed channel
  // and only its own caller's terminator would arrive → only the first PDF enriched.)
  window.__kaviPdfLib.enrich = async function(url) {
    return await enrichResult(url);
  };
})();
";

/// Metadata and thumbnail extracted from a local `PDF` for a library card.
#[derive(Clone, Debug, Deserialize)]
pub struct PdfEnrich {
    /// Optional document title from `pdf.js` metadata.
    pub title: Option<String>,
    /// Optional document author from `pdf.js` metadata.
    pub author: Option<String>,
    /// Optional JPEG data URL for the first-page thumbnail.
    #[serde(rename = "cover")]
    pub cover_url: Option<String>,
}

fn enrich_script(url: &str) -> Result<String, serde_json::Error> {
    let url_json = serde_json::to_string(url)?;
    Ok(format!(
        r"
{LIB_ENRICH_JS}
(async function(){{
  try {{
    if (window.__kaviPdfLib && window.__kaviPdfLib.enrich) {{
      var __r = await window.__kaviPdfLib.enrich({url_json});
      dioxus.send(JSON.stringify(__r));
    }} else {{
      dioxus.send(JSON.stringify({{ title: null, author: null, cover: null }}));
    }}
  }} catch (_) {{
    dioxus.send(JSON.stringify({{ title: null, author: null, cover: null }}));
  }}
  dioxus.send('');
}})();
"
    ))
}

/// Enrich a `PDF` served at a same-origin `url` (the library route for shelf
/// enrichment, or the reader route for enrich-on-open): run the pdf.js library
/// bridge and parse its `{title,author,cover}` reply. Bounded by [`ENRICH_TIMEOUT`]
/// → `None` so a hung import/render never blocks the caller.
#[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument)]
#[allow(clippy::future_not_send)]
pub async fn enrich_url(url: &str) -> Option<PdfEnrich> {
    let script = enrich_script(url).ok()?;
    let wait = async {
        let mut eval = document::eval(&script);
        while let Ok(reply) = eval.recv::<String>().await {
            if reply.is_empty() {
                break;
            }
            if let Ok(enrich) = serde_json::from_str::<PdfEnrich>(&reply) {
                return Some(enrich);
            }
        }
        None
    };
    let result = tokio::time::timeout(ENRICH_TIMEOUT, wait).await;
    #[cfg(all(debug_assertions, feature = "trace_logs"))]
    match &result {
        Ok(Some(enrich)) => tracing::trace!(
            %url,
            cover = enrich.cover_url.is_some(),
            title = enrich.title.is_some(),
            "enrich_url: bridge ok"
        ),
        Ok(None) => tracing::trace!(%url, "enrich_url: bridge sent empty (no JSON / parse fail)"),
        Err(_) => tracing::trace!(%url, "enrich_url: TIMED OUT after 25s"),
    }
    result.ok().flatten()
}

/// Enrich a LOCAL `PDF` path: read the file, serve its bytes through the library
/// route, and run [`enrich_url`]. Bytes are served, not embedded in the eval.
#[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument)]
#[allow(clippy::future_not_send)]
pub async fn enrich_local(path: &str) -> Option<PdfEnrich> {
    let bytes: Arc<[u8]> = Arc::from(std::fs::read(path).ok()?);
    let cache_id = source::cache_id(path);
    source::register_lib(cache_id.clone(), bytes);
    enrich_url(&source::lib_url(&cache_id)).await
}
