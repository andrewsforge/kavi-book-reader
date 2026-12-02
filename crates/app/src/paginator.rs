//! JavaScript paginator and safe JS calls for the webview.

mod images;
mod layout;
mod lifecycle;
mod lifecycle_perf;
mod locator;
mod opening;
mod performance;
mod render;
mod scroll_progress;
mod search;
mod tables;

pub(crate) use performance::measurement as measurement_perf;

use images::trace as image_trace;
use lifecycle::trace;
use lifecycle_perf::observe as lifecycle_observe;
use tables::trace as table_trace;

/// Paged reflow owner (runs in the webview).
///
/// Applies Rust-composed ready pages of the native layout to `#kavi-pages`,
/// keeps the prepared window around the current spread and forwards turns,
/// navigation and restore requests to the native presentation owner. State
/// lives in `window.__kaviPag`, so it survives repeated `eval`.
// Fragment macros preserve the static string and its single JavaScript closure.
pub const PAGINATOR_JS: &str = concat!(
    "\n(function(){\n",
    layout::script!(bootstrap),
    layout::script!(owner),
    lifecycle_observe!(install),
    tables::script!(),
    images::script!(),
    images::resource_script!(),
    images::fit_script!(),
    images::fitting_script!(),
    images::measure_script!(),
    images::scroll_script!(),
    render::script!(content),
    render::script!(spread),
    layout::script!(contract),
    layout::script!(report),
    locator::script!(presentation),
    locator::script!(navigation),
    render::script!(fit),
    search::script!(),
    layout::script!(publish),
    render::script!(warming),
    opening::script!(),
    locator::script!(entry_points),
    performance::script!(navigation),
    lifecycle::script!(),
    "})();\n",
);

/// Build a safe JS call to navigate to a table-of-contents entry.
///
/// # Errors
///
/// Returns an error if `href` could not be serialized as a JSON string.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn goto_script(href: &str) -> Result<String, serde_json::Error> {
    let href_json = serde_json::to_string(href)?;
    Ok(format!("window.kaviGoto && window.kaviGoto({href_json});"))
}

/// One-shot scroll restore for scroll mode, returning `{applied: y}`, `{superseded: true}`
/// or `{error: text}` through `Eval::join`.
///
/// Readiness is event-driven: the operation waits (via `MutationObserver`) for the
/// `.reader.scroll .viewport .page` root whose leading comment is `kavi-source:<id>`,
/// then for `document.fonts.ready` and the shared image-fitting owner, including
/// source and probe load/error completion, before applying any offset, including zero.
/// An absent target uses the latest pixel bookmark for this same source.
/// The actual clamped `scrollY` and resolved target are returned once;
/// a newer restore or source replacement supersedes the old request.
///
/// The ownership marker holds the `dioxus` channel object: dioxus-desktop drops the
/// native query slot once the JS object is garbage-collected, and a collection between
/// `return` and the native `join` poll would lose the result (`EvalError::Finished`,
/// DioxusLabs/dioxus#3084). The marker stays referenced until the next restore.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
#[must_use]
pub fn scroll_restore_script(source_id: u64, y: Option<f64>) -> String {
    if y.is_some_and(|value| !value.is_finite() || value < 0.0) {
        return "return {error:'Invalid scroll restore offset'};".to_owned();
    }
    let y = y.map_or_else(|| "null".to_owned(), |value| value.to_string());
    format!(
        "var id='kavi-source:{source_id}', target={y};\n\
         if(target===null){{var last=window.__kaviScrollLast;target=last&&last.source==='{source_id}'?last.y:0;}}\n\
         var mine={{channel:dioxus,source:'{source_id}',completed:false}}; window.__kaviScrollRestore=mine;\n\
         window.dispatchEvent(new Event('kavi:scroll-restore'));\n\
         function root(){{\n\
           var r=document.querySelector('.reader.scroll .viewport .page');\n\
           return (r && r.firstChild && r.firstChild.nodeType===8 && r.firstChild.nodeValue===id) ? r : null;\n\
         }}\n\
         function live(){{ return window.__kaviScrollRestore===mine; }}\n\
         var page=await new Promise(function(resolve){{\n\
           var obs=null;\n\
           function finish(value){{if(obs)obs.disconnect();window.removeEventListener('kavi:scroll-restore',check);resolve(value);}}\n\
           function check(){{\n\
             if(!live()){{finish(null);return;}}\n\
             var r=root(); if(!r) return;\n\
             finish(r);\n\
           }}\n\
           obs=new MutationObserver(check);\n\
           obs.observe(document.documentElement,{{childList:true,subtree:true}});\n\
           window.addEventListener('kavi:scroll-restore',check);\n\
           check();\n\
         }});\n\
         if(!page){{mine.completed=true;return {{superseded:true}};}}\n\
         try {{\n\
           if(document.fonts && document.fonts.ready){{ await document.fonts.ready; }}\n\
           if(!await window.__kaviPag.awaitScrollImages(page,function(){{ return live() && root()===page; }})){{mine.completed=true;return {{superseded:true}};}}\n\
         }} catch(e) {{mine.completed=true;return {{error:String(e)}}; }}\n\
         if(!live() || root()!==page){{mine.completed=true;return {{superseded:true}};}}\n\
         window.scrollTo(0, target);\n\
         var head=page.firstChild,mount=head.__kaviScrollMount||(head.__kaviScrollMount=Symbol());\n\
         window.__kaviScrollLast={{source:'{source_id}',y:window.scrollY||0,mount:mount}};\n\
         mine.completed=true;window.__kaviScrollProgress?.();return {{applied: window.scrollY||0,target:target}};"
    )
}

/// JS scroll-position stream for scroll mode: reports `scrollY` on every scroll
/// event (no debounce; the native side coalesces and persists off the UI task).
/// Each message is `"<source_id>:<y>"` so a late event cannot be saved under a
/// different book. Ends with an empty message on a new request (mode/book change).
///
/// A per-mount scalar token preserves a positive bookmark across transient zero
/// reports before restoration starts, without retaining a detached source DOM.
/// The same source-owned channel activates the header's native scroll timeline.
/// Unsupported engines paint from browser-maintained geometry in one coalesced
/// event frame (constant work, no text traversal or additional native messages).
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
#[must_use]
pub fn scroll_pos_script(source_id: u64) -> String {
    let progress = scroll_progress::SCRIPT;
    format!(
        "if (window.__kaviScrStop) {{ window.__kaviScrStop(); }}\n\
         var kaviScrId='{source_id}';\n\
         {progress}\n\
         var kaviScrSend=function(){{\n\
           kaviScrPaint();\n\
           var root=document.querySelector('.reader.scroll .viewport .page');\n\
           var head=root?.firstChild,mount=head&&(head.__kaviScrollMount||(head.__kaviScrollMount=Symbol()));\n\
           var restoring=window.__kaviScrollRestore,last=window.__kaviScrollLast;\n\
           var preserve=last?.source===kaviScrId&&last.y>0&&!(window.scrollY>0)&&\n\
             ((restoring?.source===kaviScrId&&!restoring.completed)||last.mount!==mount);\n\
           if(head?.nodeValue==='kavi-source:'+kaviScrId&&!preserve)window.__kaviScrollLast={{source:kaviScrId,y:window.scrollY||0,mount:mount}};\n\
           var last=window.__kaviScrollLast;if(last?.source===kaviScrId)dioxus.send(kaviScrId+':'+String(last.y));\n\
         }};\n\
         var kaviScrFlush=function(){{ if(document.visibilityState!=='visible'){{ kaviScrSend(); }} }};\n\
         window.addEventListener('scroll', kaviScrSend, {{ passive: true }});\n\
         document.addEventListener('visibilitychange', kaviScrFlush);\n\
         window.__kaviScrStop=function(){{\n\
           window.removeEventListener('scroll', kaviScrSend);\n\
           document.removeEventListener('visibilitychange', kaviScrFlush);\n\
           window.__kaviScrStop=null;\n\
           kaviScrSend();\n\
           kaviScrPaintStop();\n\
           dioxus.send('');\n\
         }};\n\
         kaviScrPaint();"
    )
}

/// Build a JS stream of the current spread's page numbers for the header.
///
/// The script sends `{left,right,total}` on every `kavi:pages` event and ends
/// when a new request is issued (a new relayout/mode) — then it sends an empty string.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn current_pages_script() -> String {
    #[cfg(all(debug_assertions, feature = "trace_logs"))]
    tracing::trace!(
        script_bytes = PAGINATOR_JS.len(),
        "Paginator page report channel initialized"
    );
    // Non-JSON diagnostics are traced, then ignored by the page-state decoder.
    concat!(
        "if (window.__kaviCurStop) { window.__kaviCurStop(); }\n\
         var kaviCurLast = '';\n\
         var kaviRustLast = '';\n\
         var kaviRustSend = function() {\n\
           var p=window.__kaviPag, need=p && p.rustNeed;\n\
           if(!need || !need.request || !p.rustWaiting || p.layoutSettling) return;\n\
           var key=need.request + ':' + need.epoch;\n\
           if(key===kaviRustLast) return;\n\
           kaviRustLast=key; dioxus.send('rust_layout ' + key);\n\
         };\n\
         var kaviCurSend = function() {\n\
           if (!window.kaviCurrentPages) { return; }\n\
           var pages=window.kaviCurrentPages();\n\
           var p=window.__kaviPag, n=p && p.native;\n\
           var owned=n && typeof pages.source==='string' && n.token.source===pages.source.replace('kavi-source:','');\n\
           var delta=owned ? n.tocDelta : null;\n\
           var reset=!!(owned && n.tocReset), changed=reset || (delta && Object.keys(delta).length>0);\n\
           var payload=JSON.stringify(pages);\n\
           if(payload!==kaviCurLast || changed) {\n\
             kaviCurLast=payload;\n\
             if(changed) { payload=payload.slice(0,-1)+',\\\"toc_reset\\\":'+JSON.stringify(reset)+',\\\"toc\\\":'+JSON.stringify(delta||{})+'}';\n\
               n.tocDelta=Object.create(null); n.tocReset=false; }\n\
             dioxus.send(payload);\n\
           }\n\
         };\n\
         window.__kaviCurStop = function() {\n\
           window.removeEventListener('kavi:pages', kaviCurSend);\n\
           window.removeEventListener('kavi:rust-layout', kaviRustSend);\n",
        locator::anchor_trace!(stop),
        trace!(stop),
        image_trace!(stop),
        table_trace!(stop),
        "dioxus.send('');\n\
         };\n\
         window.addEventListener('kavi:pages', kaviCurSend);\n\
         window.addEventListener('kavi:rust-layout', kaviRustSend);\n\
         kaviRustSend();\n",
        locator::anchor_trace!(listen),
        trace!(listen),
        image_trace!(listen),
        table_trace!(listen),
        "kaviCurSend();"
    )
    .to_owned()
}
