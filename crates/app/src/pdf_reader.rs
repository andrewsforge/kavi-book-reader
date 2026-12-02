//! `pdf.js` integration facade for fixed-layout `PDF` documents.
//!
//! This module embeds and serves the vendored display build assets, and exposes
//! the JavaScript glue that later tickets will evaluate inside the webview.

#[cfg(feature = "perf_metrics")]
macro_rules! pdf_timer {
    () => {
        "var pdfStarted = performance.now();"
    };
}
#[cfg(not(feature = "perf_metrics"))]
macro_rules! pdf_timer {
    () => {
        ""
    };
}
#[cfg(feature = "perf_metrics")]
macro_rules! pdf_observe {
    ($phase:literal) => { concat!(
        "window.dispatchEvent(new CustomEvent('kavi:performance',{detail:{kind:'pdf_view',phase:'",
        $phase,
        "',duration_us:(performance.now()-pdfStarted)*1000,page:page.pageNumber,rect:rect,width:g.width,height:g.height,scale:g.scale,cache_hit:guard.boundsCacheHit,accepted:true}}));"
    ) };
}
#[cfg(not(feature = "perf_metrics"))]
macro_rules! pdf_observe {
    ($phase:literal) => {
        ""
    };
}

#[cfg(feature = "perf_metrics")]
macro_rules! pdf_cache_hit {
    ($value:literal) => {
        concat!("guard.boundsCacheHit=", $value, ";")
    };
}
#[cfg(not(feature = "perf_metrics"))]
macro_rules! pdf_cache_hit {
    ($value:literal) => {
        ""
    };
}

pub mod asset;
pub mod bridge;
pub mod content_bounds;
pub mod errors;
pub mod find;
pub mod find_bar;
pub mod geometry;
pub mod lib_enrich;
pub mod open;
pub mod page_cache;
pub mod render;
pub mod source;
pub mod text;
pub mod visual_state;
pub mod zoom;

/// JavaScript glue that loads the vendored `pdf.js` display build.
///
/// The script is intentionally a classic script: callers may pass it to
/// `document::eval`, and it then uses dynamic `import()` to load the ESM display
/// module. It exposes `window.__kaviPdf.open(src)`, where `src` may be a URL
/// string, an object with `url`, or an object with `data`.
#[must_use]
#[allow(
    clippy::too_many_lines,
    reason = "One classic-script closure owns library and staged PDF worker lifetimes"
)]
pub const fn pdfjs_glue_js() -> &'static str {
    r"
(function(){
  if (window.__kaviPdf && window.__kaviPdf.open) {
    return;
  }
  const KAVI_MAX_DPR = 2;
  // Android WebView runs a document::eval script as CORS-cross-origin with a base
  // URL of about:blank, so a path-absolute import('/kavi-pdfjs/pdf.mjs') cannot be
  // resolved ('Failed to resolve module specifier'). Qualify every asset URL with
  // the page origin: identical to the bare path on desktop, but resolvable from
  // any base (and pdf.js then fetches the worker/cmaps/fonts from the same origin).
  const KAVI_ORIGIN = (window.location && window.location.origin && window.location.origin !== 'null') ? window.location.origin : '';
  function kaviAbsUrl(p) { return (typeof p === 'string' && p.charAt(0) === '/') ? (KAVI_ORIGIN + p) : p; }
  const KAVI_PDFJS_URL = KAVI_ORIGIN + '/kavi-pdfjs/pdf.mjs';
  const KAVI_PDFJS_WORKER_URL = KAVI_ORIGIN + '/kavi-pdfjs/pdf.worker.mjs';
  const KAVI_PDFJS_CMAP_URL = KAVI_ORIGIN + '/kavi-pdfjs/cmaps/';
  const KAVI_PDFJS_STANDARD_FONT_URL = KAVI_ORIGIN + '/kavi-pdfjs/standard_fonts/';
  let pdfjsPromise = null;

  function devicePixelRatioCapped() {
    return Math.min(window.devicePixelRatio || 1, KAVI_MAX_DPR);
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

  function documentSource(src) {
    if (typeof src === 'string') {
      return { url: kaviAbsUrl(src) };
    }
    if (src && typeof src === 'object') {
      if (src.data) {
        return { data: src.data };
      }
      if (src.url) {
        return { url: kaviAbsUrl(src.url) };
      }
    }
    throw new Error('PDF source must be a URL string or an object with url/data');
  }

  window.__kaviPdf = window.__kaviPdf || {};
  window.__kaviPdf.maxDpr = KAVI_MAX_DPR;
  window.__kaviPdf.devicePixelRatio = devicePixelRatioCapped;
  let staged = null;
  window.__kaviPdf.cancelPrepare = function(owner) {
    const slot = staged;
    if (!slot || (owner && slot.owner !== owner)) { return; }
    staged = null;
    slot.cancelled = true;
    if (slot.render) { slot.render.cancel(); }
    if (slot.task) { void slot.task.destroy().catch(function(){ console.warn('PDF preparation cleanup failed'); }); }
  };
  window.__kaviPdf.prepare = async function(src, destination, owner, requestedPage) {
    window.__kaviPdf.cancelPrepare();
    const slot = { owner: owner, url: documentSource(destination).url, cancelled: false, prepared: false };
    staged = slot;
    try {
      const lib = await pdfjsLib();
      if (slot.cancelled || staged !== slot) { return { ok: false }; }
      slot.task = lib.getDocument(Object.assign(documentSource(src), {
        cMapUrl: KAVI_PDFJS_CMAP_URL, cMapPacked: true, standardFontDataUrl: KAVI_PDFJS_STANDARD_FONT_URL
      }));
      slot.doc = await slot.task.promise;
      if (slot.cancelled || staged !== slot) { return { ok: false }; }
      const page = await slot.doc.getPage(Math.min(slot.doc.numPages, Math.max(1, requestedPage)));
      const full = page.getViewport({scale: 1});
      const viewport = page.getViewport({scale: Math.min(1, 256 / Math.max(full.width, full.height))});
      const canvas = document.createElement('canvas');
      canvas.width = Math.max(1, Math.ceil(viewport.width));
      canvas.height = Math.max(1, Math.ceil(viewport.height));
      slot.render = page.render({canvasContext: canvas.getContext('2d'), viewport: viewport});
      await slot.render.promise;
      canvas.width = canvas.height = 0;
      if (slot.cancelled || staged !== slot) { return { ok: false }; }
      slot.render = null;
      slot.prepared = true;
      return { ok: true };
    } catch (error) {
      window.__kaviPdf.cancelPrepare(owner);
      return { ok: false, password: error && error.name === 'PasswordException' };
    }
  };
  window.__kaviPdf.open = async function(src) {
    const lib = await pdfjsLib();
    window.__kaviPdf.lib = lib;
    if (staged && staged.prepared && staged.url === documentSource(src).url) {
      const doc = staged.doc;
      staged = null;
      window.__kaviPdf.document = doc;
      window.__kaviPdf.pageCount = doc.numPages;
      return doc.numPages;
    }
    const loadingTask = lib.getDocument(Object.assign(documentSource(src), {
      cMapUrl: KAVI_PDFJS_CMAP_URL,
      cMapPacked: true,
      standardFontDataUrl: KAVI_PDFJS_STANDARD_FONT_URL
    }));
    const doc = await loadingTask.promise;
    window.__kaviPdf.document = doc;
    window.__kaviPdf.pageCount = doc.numPages;
    return doc.numPages;
  };
})();
"
}
