//! Bridge-scoped fit-mode changes and owned page-render cancellation.

/// Included inside the bridge closure so generation and DOM ownership remain shared.
macro_rules! view_mode_js {
    () => {
        r"
  var pageRenderTask = null;
  bridge.viewMode = 'full';
  bridge.viewRevision = 0;
  bridge.renderedView = -1;
  function cancelPageRender() {
    if (pageRenderTask) { pageRenderTask.cancel(); }
    pageRenderTask = null;
  }
  bridge.setViewMode = function(mode, seq) {
    if (seq !== documentSeq || (mode !== 'full' && mode !== 'content')) { return false; }
    if (mode === bridge.viewMode) { return true; }
    bridge.viewMode = mode;
    bridge.viewRevision += 1;
    generation += 1;
    cancelPageRender();
    window.__kaviPdfBounds.cancelPending();
    if (window.__kaviSlideAbort) { window.__kaviSlideAbort(); }
    if (window.__kaviPdfCache) { window.__kaviPdfCache.reset(); }
    if (bridge.currentPage) {
      void bridge.goto(bridge.currentPage).catch(function(error) {
        console.error('PDF fit-mode rendering failed', error);
      });
    }
    return true;
  };
"
    };
}

/// Open a PDF with its initial fit mode, keeping the one-shot channel alive.
///
/// # Errors
/// Returns a JSON encoding error for the source URL.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn open_script(
    url: &str,
    mode: crate::history::pdf_view::Mode,
) -> Result<String, serde_json::Error> {
    let url = serde_json::to_string(url)?;
    let mode = mode.token();
    Ok(format!(
        r"window.__kaviPdfOpenChannel = dioxus;
try {{ return await window.__kaviPdfBridge.open({url},'{mode}'); }}
catch(e) {{
  var bridge=window.__kaviPdfBridge;
  return {{error:bridge&&bridge.classifyOpenError?bridge.classifyOpenError(e):'unknown',
    detail:String((e&&e.name)||'?')+': '+String((e&&e.message)||e)}};
}}"
    ))
}
