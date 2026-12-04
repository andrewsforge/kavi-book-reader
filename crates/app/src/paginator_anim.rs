//! Page-turn animation request bridge for the webview.

#[cfg(target_os = "android")]
pub mod curl;
pub mod gesture;
pub mod slide;

use crate::settings::PageAnim;

const SLIDE_CSS: &str = r"
.kavi-slide-overlay {
    position: fixed; inset: 0; overflow: hidden; pointer-events: none; z-index: 4;
}
/* The whole page slides — INCLUDING its background — across the FULL window, so
   the backdrop is never cut at the header line. Each layer fills the window and
   carries the same image as .reader::before (so it lines up at rest and drags as
   one piece); the text columns live in an inner box matched to #kavi-pages. */
.kavi-slide-layer {
    position: absolute; inset: 0; overflow: hidden; will-change: transform;
    background-color: var(--content-bg); color: var(--content-fg);
    background-image: var(--bg-img, none); background-size: cover;
    background-position: center; background-repeat: no-repeat;
}
/* Two-page spread: a half image per column, like .reader.paged.cols2::before. */
.kavi-slide-two .kavi-slide-layer {
    background-image: var(--bg-img, none), var(--bg-img-mirror, var(--bg-img, none));
    background-size: 50% 100%, 50% 100%;
    background-position: left center, right center;
}
.kavi-slide-content {
    position: absolute; display: flex; gap: var(--gutter); justify-content: center;
    padding: var(--m-top) var(--m-right) var(--m-bottom) var(--m-left);
    overflow: hidden;
}
.kavi-slide-content .kavi-col { flex: 0 0 auto; }
.kavi-slide-content .page { hyphens: none; }
/* Match the live PDF host's configured screen padding during every slide. */
.kavi-slide-fixed .kavi-slide-content { align-items: center;
    padding: var(--m-top) var(--m-right) var(--m-bottom) var(--m-left); }
.kavi-slide-fixed .kavi-slide-content .kavi-col { align-items: center; justify-content: center; }
";

/// JavaScript entrypoint that separates page-turn requests from page commits.
///
/// `Instant` keeps the existing immediate page commit. `Slide` delegates to the
/// slide animator. `Curl` delegates to the Android CSS 3D curl animator when it
/// is available, then falls back to slide and finally to an immediate commit.
///
/// Fixed-layout turns are owned operations: `kaviRequestTurn` creates one request
/// `{turn, dir, target, animator, ...}` in `window.__kaviTurnState` and refuses
/// another while it is pending. The animator claims the request when its visual
/// starts (`kaviTurnBegin` returns the turn id) and reports back with that id
/// (`kaviTurnSettled(turn, dir, committed)`); a committed turn is also
/// acknowledged by the native side for the same id (`kaviTurnAck`). The request
/// is released only by those outcomes; there is no elapsed-time release. A
/// native `Rejected` reply reconciles the still-current reader to the
/// authoritative page before the release. Commits that no request owns (a drag
/// started without a request) are still reported natively under their own id.
pub const PAGINATOR_ANIM_JS: &str = r"
(function(){
  var P = window.__kaviPag || (window.__kaviPag = {});
  // Request state lives on window, not in this closure: the script is evaluated
  // again on every book open, and outcomes must reach the request that is
  // actually pending, whichever evaluation created it.
  var T = window.__kaviTurnState || (window.__kaviTurnState = {request: null, seq: 0});
  if(P.anim == null){ P.anim = 'Instant'; }
  function normalDir(dir){
    if(dir === 'next' || dir === 'forward' || dir === 'fwd' || dir === 1){ return 'next'; }
    if(dir === 'prev' || dir === 'back' || dir === 'backward' || dir === -1){ return 'prev'; }
    return null;
  }
  function commitNow(dir){
    if(window.__kaviActiveModal?.blocked)return false;
    var api = window.__kaviPag || {};
    if(api.commit){ return api.commit(dir); }
    if(dir === 'next' && window.kaviNext){ window.kaviNext(); return true; }
    if(dir === 'prev' && window.kaviPrev){ window.kaviPrev(); return true; }
    return false;
  }
  function startTurn(nd){
    P = window.__kaviPag || (window.__kaviPag = {});
    var mode = P.anim || 'Instant';
    P.lastTurnMode = mode;
    if(mode === 'Curl'){
      if(window.__kaviCurlTurn && window.__kaviCurlTurn(nd)){ return; }
      if(window.__kaviSlideTurn && window.__kaviSlideTurn(nd)){ return; }
    } else if(mode === 'Slide'){
      if(window.__kaviSlideTurn && window.__kaviSlideTurn(nd)){ return; }
    }
    // Immediate commit: the visual is the commit itself, so the outcome is
    // reported with the commit's terminal result, a boolean or its promise.
    var req = T.request;
    var turn = req && req.dir === nd && req.animator == null ? req.turn : 0;
    if(turn){ req.animator = turn; req.committing = true; }
    var outcome;
    try { outcome = commitNow(nd); } catch (_) { outcome = false; }
    Promise.resolve(outcome).then(function(ok){ settle(turn, nd, !!ok); }, function(){ settle(turn, nd, false); });
  }
  function prepareTurn(dir){
    var api = window.__kaviPag || {};
    if(!api.prepareTurn){ return true; }
    try {
      return api.prepareTurn(dir);
    } catch (_) {
      return false;
    }
  }
  function releaseRequest(req){
    if(req && T.request === req){ T.request = null; }
  }
  // Both halves of a committed turn must report before the request is released:
  // the animator's visual completion and the native acknowledgement. A cancelled
  // or rolled-back visual releases at once (nothing was committed, so no ack comes).
  function maybeRelease(req){
    if(req.cancelled || (req.visualDone && req.acked && !req.reconciling)){ releaseRequest(req); }
  }
  // Animator outcome for the turn id it was started with. Outcomes of a visual
  // that belongs to no pending request (drag started without a request, or a
  // request already released) are ignored here; their commit is still reported
  // to the native side by kaviFixedTurnCommitted.
  function settle(turn, dir, committed){
    var req = T.request;
    if(!req || !turn || req.turn !== turn){ return; }
    if(committed){ req.visualDone = true; }
    else { req.cancelled = true; }
    maybeRelease(req);
  }
  // The animator claims the pending request when its visual starts (beginTurn)
  // and gets the id it must report back with; 0 means 'no owner'.
  window.kaviTurnBegin = function(dir){
    var req = T.request;
    if(!req || req.dir !== normalDir(dir) || req.animator != null){ return 0; }
    req.animator = req.turn;
    return req.turn;
  };
  window.kaviTurnCommitting = function(turn){
    var req=T.request;if(req && req.turn===turn)req.committing=true;
  };
  window.kaviTurnSettled = function(turn, dir, committed){ settle(turn, normalDir(dir), !!committed); };
  // Every committed fixed turn is reported to the native side, whether or not a
  // request owns it: a drag that started without a request still moved the page.
  // The reply is correlated by turn id; an ownerless commit gets its own id.
  window.kaviFixedTurnCommitted = function(dir, target){
    var req = T.request;
    var owned = !!(req && req.dir === dir && req.target == null);
    var turn = owned ? req.turn : ++T.seq;
    if(owned){ req.target = target; }
    if(window.__kaviPdfTurn){
      window.__kaviPdfTurn({turn: turn, target: target});
    } else if(owned){
      req.acked = true;
      maybeRelease(req);
    }
  };
  // Native acknowledgement {turn, page, outcome}. Only the pending request with the
  // same turn id is affected; an outcome for an older/foreign turn is ignored.
  // Rejected: the authoritative page differs from the optimistic commit, so the
  // still-current reader is reconciled to it before the request is released.
  window.kaviTurnAck = function(ack){
    var req = T.request;
    if(!ack || !req || req.turn !== ack.turn){ return; }
    req.acked = true;
    if(ack.outcome === 'rejected' && ack.page && window.__kaviPdfBridge && window.__kaviPdfBridge.goto){
      req.reconciling = true;
      window.__kaviPdfBridge.goto(ack.page).then(function(){
        req.reconciling = false; maybeRelease(req);
      }, function(){
        req.reconciling = false; maybeRelease(req);
      });
      return;
    }
    maybeRelease(req);
  };
  // Reader replacement (book/mode change, unmount): the pending request belongs
  // to the old reader and is dropped, and an animator still running for it is
  // aborted without a commit so it cannot commit into the next reader.
  window.kaviTurnReset = function(){
    T.request = null;
    if(window.__kaviSlideAbort){ window.__kaviSlideAbort(); }
    if(window.__kaviCurlAbort){ window.__kaviCurlAbort(); }
  };
  // A page rendered directly (first render, restore, resize, find) while a
  // request has not committed yet: that request's turn was cancelled by the
  // renderer, not by its animator. The page announced by the request's own
  // commit is not a cancellation.
  if(!window.__kaviTurnPageReadyBound){
    window.__kaviTurnPageReadyBound = true;
    window.addEventListener('kavi:pdf-page-ready', function(e){
      var S = window.__kaviTurnState, req = S && S.request;
      if(!req || req.target != null || !e.detail){ return; }
      var cache = window.__kaviPdfCache;
      var state = cache && cache.state ? cache.state() : null;
      if(state && state.mode === 'turning'){ return; }
      req.cancelled = true;
      if(S.request === req){ S.request = null; }
    });
  }
  if(!window.__kaviTurnModalBound){
    window.__kaviTurnModalBound=true;
    window.addEventListener('kavi:modal-state',function(){
      var state=window.__kaviTurnState,req=state&&state.request;
      if(req&&(req.target!=null||req.committing))return; // Preserve an already accepted commit and its acknowledgement.
      if(req){req.cancelled=true;state.request=null;}
      if(window.__kaviSlideAbort)window.__kaviSlideAbort();
      if(window.__kaviCurlAbort)window.__kaviCurlAbort();
    });
  }
  function launchPreparedTurn(nd, req, epoch){
    if(window.__kaviActiveModal?.blocked||(window.__kaviActiveModal?.epoch||0)!==epoch){releaseRequest(req);return;}
    if(req && T.request !== req){ return; }
    startTurn(nd);
  }
  window.kaviRequestTurn = function(dir, expectedEpoch){
    if(window.__kaviActiveModal?.blocked)return;
    var epoch=window.__kaviActiveModal?.epoch||0;
    if(expectedEpoch!=null && expectedEpoch!==epoch)return;
    P = window.__kaviPag || (window.__kaviPag = {});
    var nd = normalDir(dir);
    if(!nd){ return; }
    var req = null;
    if(P.fixed){
      if(T.request){ return; }
      T.seq += 1;
      req = {turn: T.seq, dir: nd, target: null, animator: null, visualDone: false, acked: false, cancelled: false, reconciling: false};
      T.request = req;
    }
    var ready = prepareTurn(nd);
    if(ready === true){
      launchPreparedTurn(nd, req, epoch);
      return;
    }
    if(ready && typeof ready.then === 'function'){
      ready.then(function(ok){
        if(ok){ launchPreparedTurn(nd, req, epoch); }
        else { releaseRequest(req); }
      }).catch(function(){ releaseRequest(req); });
      return;
    }
    if(ready){ launchPreparedTurn(nd, req, epoch); }
    else { releaseRequest(req); }
  };
})();
";

/// Build a script that publishes the current page-turn animation mode to JS.
///
/// # Errors
///
/// Returns an error if the animation mode cannot be serialized as JSON.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn page_anim_script(page_anim: PageAnim) -> Result<String, serde_json::Error> {
    let page_anim_json = serde_json::to_string(&page_anim)?;
    let slide_css_json = serde_json::to_string(SLIDE_CSS)?;
    #[cfg(target_os = "android")]
    let curl_css_json = serde_json::to_string(curl::CURL_CSS)?;
    #[cfg(not(target_os = "android"))]
    let curl_css_json = serde_json::to_string("")?;
    Ok(format!(
        "window.__kaviPag = window.__kaviPag || {{}};\
         (function(id, css){{\
           var style = document.getElementById(id);\
           if (!style) {{\
             style = document.createElement('style');\
             style.id = id;\
             (document.head || document.documentElement).appendChild(style);\
           }}\
           if (style.textContent !== css) {{ style.textContent = css; }}\
         }})('kavi-slide-style', {slide_css_json});\
         (function(id, css){{\
           if (!css) {{ return; }}\
           var style = document.getElementById(id);\
           if (!style) {{\
             style = document.createElement('style');\
             style.id = id;\
             (document.head || document.documentElement).appendChild(style);\
           }}\
           if (style.textContent !== css) {{ style.textContent = css; }}\
         }})('kavi-curl-style', {curl_css_json});\
         window.__kaviPag.anim = {page_anim_json};"
    ))
}
