//! Document-capture gesture bridge for paged page turns.

#[cfg(feature = "perf_metrics")]
macro_rules! observation {
    ($body:literal) => {
        $body
    };
}
#[cfg(not(feature = "perf_metrics"))]
macro_rules! observation {
    ($body:literal) => {
        ""
    };
}

/// JavaScript gesture handler for tap and swipe page-turn requests.
///
/// The listeners stay on `document` in capture phase because `WebKitGTK` can miss
/// target-level pointer events after drag gestures.
pub const GESTURE_JS: &str = concat!(
    r"
(function(){
  if(window.__kaviTapGlobal) return;
  window.__kaviTapGlobal = true;

  var tapOn=false, tapX=0, tapY=0, pointerId=null, captured=false, captureDir=null;
  var owner=null, travel=0;
",
    observation!("  var swipeStarted=0;\n"),
    r"
  var captureThreshold=6;
  var selectTimer=null, selecting=false;
  var selectDelay=450, selectMoveThreshold=10;
  var fixedPointers=new Map(), pinching=false, panning=false, pinchGesture=false;

  // Recent pointer samples for release-velocity (flick detection). Each entry is
  // {t: DOMHighResTimeStamp ms, x: clientX css-px}; trimmed to a short window.
  var moves=[];
  function pushMove(t, x){
    moves.push({t:t, x:x});
    var cutoff=t-120;
    while(moves.length>2 && moves[0].t<cutoff){ moves.shift(); }
    if(moves.length>10){ moves.shift(); }
  }
  function velocityX(){
    if(moves.length<2){ return 0; }
    var a=moves[0], b=moves[moves.length-1], dt=b.t-a.t;
    return dt>0 ? (b.x-a.x)/dt : 0;
  }

  function pag(){ return window.__kaviPag || (window.__kaviPag = {}); }
  function inPages(e){
    var root=document.getElementById('kavi-pages');
    // A previous settle may replace its columns in window capture. The event
    // path still identifies the reader that received this contact.
    return root && (e.composedPath?e.composedPath().includes(root):root.contains(e.target));
  }
  function pageBox(){
    var pages=document.getElementById('kavi-pages');
    return pages ? pages.getBoundingClientRect() : {left:0, top:0, width:window.innerWidth, height:window.innerHeight};
  }
  // Fixed-layout progress retains its existing full-window contract.
  function pageWidth(){ return Math.max(1, pageBox().width); }
  // Two-page spread: a swipe may turn only the page it starts over, and only the
  // natural way — grab the RIGHT page to flip forward (next), the LEFT page to
  // flip back (prev), exactly like a real book. The opposite direction on a half
  // is a no-op (you cannot drag the other page, nor bend your page backwards).
  // `originX` is where the gesture started; single column has no halves (null =
  // no restriction). The split is the spine at the spread's centre.
  function allowedDir(originX){
    var P=pag();
    if(!P.columnCount || P.columnCount() <= 1){ return null; }
    var box=pageBox();
    return originX < box.left + box.width / 2 ? 'prev' : 'next';
  }
  function captureFor(dx, originX){
    var dir = dx < 0 ? 'next' : 'prev';
    var allow = allowedDir(originX);
    return (allow && dir !== allow) ? null : dir;
  }
  // A contact owns one source, spread and leaf. Movement never selects another
  // leaf, and Y movement has no independent next/previous meaning.
  function grip(){
    var P=pag(), box=pageBox(), columns=P.columnCount?P.columnCount():1,root=document.getElementById('kavi-pages');
    return {pag:P, root:root, source:root.getAttribute('data-kavi-source'), epoch:P.rustEpoch,
      page:P.currentIndex?P.currentIndex():0, columns:columns, mode:P.anim,
      frame:{left:box.left,top:box.top,width:Math.max(1,box.width),height:box.height,columns:columns},
      dir:columns>1?(tapX<box.left+box.width/2?'prev':'next'):null};
  }
  function gripCurrent(){
    var P=pag();
    return owner && !P.fixed && owner.pag===P && owner.root===document.getElementById('kavi-pages') &&
      owner.root.isConnected && owner.epoch===P.rustEpoch && owner.mode===P.anim &&
      owner.source===owner.root.getAttribute('data-kavi-source') &&
      owner.page===(P.currentIndex?P.currentIndex():0) && !P.rustWaiting && !P.layoutSettling;
  }
  function directed(dx,dir){return dir==='next'?-dx:dir==='prev'?dx:0;}
  function captureMovement(dx,dy){
    if(fixedMode()){
      if(!captured && Math.hypot(dx,dy)>captureThreshold){captured=true;captureDir=captureFor(dx,tapX);}
      return;
    }
    if(Math.hypot(dx,dy)>captureThreshold)captured=true;
    if(!owner || captureDir)return;
    if(!owner.dir && Math.abs(dx)>captureThreshold)owner.dir=dx<0?'next':'prev';
    if(directed(dx,owner.dir)>captureThreshold)captureDir=owner.dir;
  }
  function abortReaderDrag(){
    if(pag().gesture)pag().gesture.cancelled=true;
    if(window.__kaviCurlAbort)window.__kaviCurlAbort();
    if(window.__kaviSlideAbort)window.__kaviSlideAbort();
  }
  function cancelReaderGesture(){
    var dragging=tapOn && !!owner;
    clearSelectTimer();
    tapOn=false;pointerId=null;captured=false;captureDir=null;owner=null;
    var g=pag().gesture;if(g){g.released=true;g.cancelled=true;g.dir=null;}
    if(dragging)abortReaderDrag();
  }
  window.__kaviCancelReaderGesture=cancelReaderGesture;
  function cornerFor(x, y){
    var box=owner?owner.frame:pageBox(), midX=box.left + box.width / 2, midY=box.top + box.height / 2;
    var side=x < midX ? 'left' : 'right';
    var edge=y < midY ? 'top' : 'bottom';
    return side + '-' + edge;
  }
  function gesturePayload(e, dx, dy, released){
    return {
      origin:{x:tapX,y:tapY},
      pointer:e.pointerId,
      grip:owner?owner.frame:null,
      x:e.clientX,
      vec:{dx:dx,dy:dy},
      vx:velocityX(),
      progress:Math.max(0,Math.min(1,(fixedMode()?Math.abs(dx):directed(dx,captureDir))/(owner?owner.frame.width:pageWidth()))),
      dir:captureDir,
      released:released,
      corner:cornerFor(tapX, tapY)
    };
  }
  function requestTurn(dir){
    if(window.kaviRequestTurn){ window.kaviRequestTurn(dir); return; }
    var P=pag();
    if(P.commit){ P.commit(dir); return; }
    if(dir === 'next' && window.kaviNext){ window.kaviNext(); return; }
    if(dir === 'prev' && window.kaviPrev){ window.kaviPrev(); }
  }
  function clearSelectTimer(){
    if(selectTimer){ clearTimeout(selectTimer); selectTimer=null; }
  }
  function fixedMode(){ return !!pag().fixed; }
  function zoom(){
    return window.__kaviPdfZoom || {};
  }
  function zoomIsFit(){
    var z=zoom();
    return !z.isFit || z.isFit();
  }
  function firstFixedPointer(){
    var out=null;
    fixedPointers.forEach(function(value, key){ if(!out){ out={id:key, p:value}; } });
    return out;
  }
  function fixedPointerPair(){
    var pair=[];
    fixedPointers.forEach(function(value){ if(pair.length<2){ pair.push(value); } });
    return pair.length === 2 ? pair : null;
  }
  function cancelSelectingNow(){
    if(!selecting){ return; }
    selecting=false;
    if(window.__kaviPdfText && window.__kaviPdfText.disable){
      window.__kaviPdfText.disable();
    }
    if(window.__kaviPdfCache && window.__kaviPdfCache.endSelecting){
      window.__kaviPdfCache.endSelecting();
    }
  }
  function beginPanningAt(x, y){
    var cache=window.__kaviPdfCache, z=zoom();
    if(!cache || !cache.beginPanning || !z.panStart || zoomIsFit()){ return false; }
    if(!cache.beginPanning()){ return false; }
    z.panStart(x, y);
    panning=true;
    return true;
  }
  function endPanning(){
    if(!panning){ return; }
    panning=false;
    if(zoom().panEnd){ zoom().panEnd(); }
    if(window.__kaviPdfCache && window.__kaviPdfCache.endPanning){
      window.__kaviPdfCache.endPanning();
    }
  }
  function endPinching(){
    if(!pinching){ return; }
    pinching=false;
    if(zoom().pinchEnd){ zoom().pinchEnd(); }
    if(window.__kaviPdfCache && window.__kaviPdfCache.endPinching){
      window.__kaviPdfCache.endPinching();
    }
  }
  // Force the fixed-layout gesture layer back to a clean idle state. A pinch on some
  // WebViews drops the SECOND finger's pointerup/pointercancel, leaving a phantom
  // entry in fixedPointers and the page cache stuck in 'pinching'/'panning'. From
  // then on every touch is counted as a 2-finger pinch, beginPinching fails on the
  // non-idle cache, and nothing pans or turns -- the reader looks frozen. Resetting
  // both the JS flags and the cache interaction mode lets input recover.
  function resetFixedInteraction(){
    fixedPointers.clear();
    if(pinching && zoom().pinchCancel){ zoom().pinchCancel(); }
    pinching=false; panning=false; pinchGesture=false; pointerId=null;
    var cache=window.__kaviPdfCache;
    if(cache){ if(cache.endPinching){ cache.endPinching(); } if(cache.endPanning){ cache.endPanning(); } }
  }
  function beginSelecting(){
    var cache=window.__kaviPdfCache, text=window.__kaviPdfText;
    if(!cache || !cache.beginSelecting || !text || !text.enable || !text.anchorAt){ return false; }
    if(!cache.beginSelecting()){ return false; }
    if(!text.enable() || !text.anchorAt(tapX, tapY)){
      if(text.disable){ text.disable(); }
      if(cache.endSelecting){ cache.endSelecting(); }
      return false;
    }
    selecting=true;
    return true;
  }
  function endSelectingSoon(){
    if(!selecting){ return false; }
    selecting=false;
    setTimeout(function(){
      if(window.__kaviPdfCache && window.__kaviPdfCache.endSelecting){
        window.__kaviPdfCache.endSelecting();
      }
      if(window.__kaviPdfText && window.__kaviPdfText.disable){
        window.__kaviPdfText.disable();
      }
    }, 0);
    return true;
  }
  function startSelectTimer(){
    clearSelectTimer();
    if(!fixedMode()){ return; }
    selectTimer=setTimeout(function(){
      selectTimer=null;
      if(tapOn && !captured && fixedMode()){ beginSelecting(); }
    }, selectDelay);
  }

  document.addEventListener('pointerdown', function(e){
    var preview=window.__kaviImagePreview;
    if(e.defaultPrevented || (preview && preview.isOpen())) return;
    if(e.pointerType === 'mouse' && e.button !== 0) return;
    if(!inPages(e)) return;
    if(!fixedMode() && e.target.closest('a,button,input,select,textarea,[role=button]')){
      cancelReaderGesture();return;
    }
    if(!fixedMode() && !e.isPrimary){
      cancelReaderGesture();
      if(preview) preview.suppressClick();
      if(pag().gesture){ pag().gesture.released=true; pag().gesture.cancelled=true; }
      return;
    }
    if(fixedMode()){
      // Self-heal a wedged multi-touch state before tracking this pointer. When a
      // fresh touch sequence begins fixedPointers must be empty; survivors are
      // phantoms from a release the WebView dropped after a pinch (see
      // resetFixedInteraction). A real finger emits a move event every frame, so its
      // timestamp is never stale; prune any tracked pointer idle for >0.7 s, and on
      // the primary (first) pointer clear leftovers outright; if that empties the map
      // while flags/cache are still engaged, reset.
      var stale=false;
      fixedPointers.forEach(function(v, k){ if(e.timeStamp - (v.t||0) > 700){ fixedPointers.delete(k); stale=true; } });
      if(e.isPrimary && fixedPointers.size){ fixedPointers.clear(); stale=true; }
      if(stale && fixedPointers.size === 0){ resetFixedInteraction(); }
      fixedPointers.set(e.pointerId, {x:e.clientX, y:e.clientY, t:e.timeStamp});
      if(fixedPointers.size === 2){
        clearSelectTimer();
        cancelSelectingNow();
        tapOn=false; pointerId=null; captured=false; captureDir=null;
        var cache=window.__kaviPdfCache;
        // On a zoomed page the first finger starts a pan before the second finger
        // arrives. Closing only the local `panning` flag leaves the PDF cache in
        // mode='panning', so beginPinching() refuses to start and all later input is
        // blocked. End the cache pan before switching the sequence to pinch.
        if(panning){ endPanning(); }
        else if(cache && cache.state && cache.state().mode === 'panning' && cache.endPanning){ cache.endPanning(); }
        pinchGesture=true; panning=false;
        var pair=fixedPointerPair(), z=zoom();
        if(pair && cache && cache.beginPinching && z.pinchStart && cache.beginPinching()){
          z.pinchStart(pair[0].x, pair[0].y, pair[1].x, pair[1].y);
          pinching=true;
        }
        return;
      }
      if(fixedPointers.size > 2){ return; }
      if(!zoomIsFit()){
        clearSelectTimer();
        tapOn=false; pointerId=e.pointerId; captured=false; captureDir=null;
        pinchGesture=false;
        beginPanningAt(e.clientX, e.clientY);
        return;
      }
    }
    clearSelectTimer();
    selecting=false;
    tapOn=true; tapX=e.clientX; tapY=e.clientY; pointerId=e.pointerId;
    captured=false; captureDir=null;travel=0;
    owner=fixedMode()?null:grip();
",
    observation!("    swipeStarted=performance.now();\n"),
    r"
    moves=[{t:e.timeStamp, x:e.clientX}];
    pag().gesture=gesturePayload(e, 0, 0, false);
    startSelectTimer();
  }, true);

  document.addEventListener('pointermove', function(e){
    if(window.__kaviImagePreview && window.__kaviImagePreview.isOpen()) return;
    if(owner && !gripCurrent()){cancelReaderGesture();return;}
    if(fixedMode() && fixedPointers.has(e.pointerId)){
      fixedPointers.set(e.pointerId, {x:e.clientX, y:e.clientY, t:e.timeStamp});
      if(pinching){
        var pair=fixedPointerPair();
        if(pair && zoom().pinchMove){
          zoom().pinchMove(pair[0].x, pair[0].y, pair[1].x, pair[1].y);
        }
        return;
      }
      if(panning){
        if(zoom().panMove){ zoom().panMove(e.clientX, e.clientY); }
        return;
      }
      if(pinchGesture){ return; }
    }
    if(!tapOn || (pointerId != null && e.pointerId !== pointerId)) return;
    if(!fixedMode() && !gripCurrent()){cancelReaderGesture();return;}
    var dx=e.clientX-tapX, dy=e.clientY-tapY;
    travel=Math.max(travel,Math.abs(dx),Math.abs(dy));
    pushMove(e.timeStamp, e.clientX);
    if(fixedMode() && selectTimer && Math.sqrt(dx*dx + dy*dy) > selectMoveThreshold){
      clearSelectTimer();
    }
    if(selecting){
      pag().gesture=gesturePayload(e, dx, dy, false);
      if(window.__kaviPdfText && window.__kaviPdfText.extendTo){
        window.__kaviPdfText.extendTo(e.clientX, e.clientY);
      }
      return;
    }
    captureMovement(dx,dy);
    pag().gesture=gesturePayload(e, dx, dy, false);
  }, true);

  document.addEventListener('pointercancel', function(e){
    if(fixedMode() && fixedPointers.has(e.pointerId)){
      clearSelectTimer();
      fixedPointers.clear();
      if(pinching){
        pinching=false;
        if(zoom().pinchCancel){ zoom().pinchCancel(); }
        if(window.__kaviPdfCache && window.__kaviPdfCache.endPinching){
          window.__kaviPdfCache.endPinching();
        }
      }
      endPanning();
      cancelSelectingNow();
      var FP=pag();
      if(FP.gesture){ FP.gesture.released=true; FP.gesture.cancelled=true; }
      tapOn=false; pointerId=null; captured=false; captureDir=null; pinchGesture=false;
      return;
    }
    if(tapOn && (pointerId == null || e.pointerId === pointerId)){
      clearSelectTimer();
      var P=pag();
      if(P.gesture){ P.gesture.released=true; P.gesture.cancelled=true; }
      tapOn=false; pointerId=null; captured=false; captureDir=null;owner=null;
      endSelectingSoon();
    }
  }, true);

  document.addEventListener('pointerup', function(e){
    if(e.defaultPrevented || (window.__kaviImagePreview && window.__kaviImagePreview.isOpen())) return;
    if(owner && !gripCurrent()){cancelReaderGesture();return;}
    if(fixedMode() && fixedPointers.has(e.pointerId)){
      fixedPointers.delete(e.pointerId);
      if(pinching){
        endPinching();
        // Do not continue a pinch as a one-finger pan. On Android WebView the final
        // pointerup of the remaining finger can be dropped after a pinch release; if
        // we enter panning here, the cache stays in 'panning' with no physical touch
        // active and the reader appears frozen. A new one-finger touch starts panning.
        fixedPointers.clear();
        pinchGesture=false; pointerId=null;
        return;
      }
      if(panning){
        if(fixedPointers.size === 0){
          endPanning();
          pointerId=null; pinchGesture=false;
        }
        return;
      }
      if(pinchGesture){
        if(fixedPointers.size === 0){ pinchGesture=false; pointerId=null; }
        return;
      }
    }
    if(!tapOn || (pointerId != null && e.pointerId !== pointerId)) return;
    if(!fixedMode() && !gripCurrent()){cancelReaderGesture();return;}
    tapOn=false; pointerId=null;
    var dx=e.clientX-tapX, dy=e.clientY-tapY;
    travel=Math.max(travel,Math.abs(dx),Math.abs(dy));
    pushMove(e.timeStamp, e.clientX);
    captureMovement(dx,dy);
    pag().gesture=gesturePayload(e, dx, dy, true);
    clearSelectTimer();
    if(endSelectingSoon()){
      captured=false; captureDir=null;
      return;
    }
    // Hold cancellation (6px) is independent from the reader's tap slop (12px).
    // A small aborted drag must not keep ownership of an eventual zone tap.
    if(!fixedMode() && captured && travel<=12){
      abortReaderDrag();
      captured=false;captureDir=null;
    }
    if(!fixedMode() && captured){
      // An active animator settles this one drag. Do not also dispatch a new
      // automatic turn: release may be returning the original leaf to rest.
      var P=pag(), distance=Math.max(0,directed(dx,captureDir));
      if(distance<=captureThreshold && P.gesture)P.gesture.cancelled=true;
",
    observation!(
        r"
      window.dispatchEvent(new CustomEvent('kavi:performance',{detail:{kind:'page_gesture',phase:'released',
        source:captureDir||owner.dir||'none',entries:owner.page,columns:owner.columns,
        distance:distance,duration_us:(performance.now()-swipeStarted)*1000}}));
"
    ),
    r"
      if(!P.curlActive && !P.slideActive && captureDir && distance>40)requestTurn(captureDir);
      if(window.__kaviImagePreview)window.__kaviImagePreview.suppressClick();
      captured=false;captureDir=null;owner=null;
      return;
    }
    // Fixed-layout PDF keeps its existing fit-swipe and pinch/pan contract.
    if(fixedMode() && Math.abs(dx) > 40 && Math.abs(dx) > Math.abs(dy)){
      // Only turn when the swipe direction is allowed for the half it started on;
      // a wrong-half swipe is swallowed (no turn), never flips the other page.
      var dir=captureFor(dx, tapX);
      if(dir){
        if(window.getSelection){ window.getSelection().removeAllRanges(); }
        requestTurn(dir);
      }
      captured=false; captureDir=null;
      return;
    }
    if((fixedMode() || !captured) && Math.abs(dx) <= 12 && Math.abs(dy) <= 12){
      // Tap zones, identical for fixed (PDF) and reflow: the wide outer bands
      // (each 40% of the width) turn a page with the configured method (via
      // requestTurn -> kaviRequestTurn); only the NARROW center 20% toggles the
      // bottom menu (the previous center-third was too wide and swallowed turns).
      // A zoomed fixed view never reaches here -- pointerdown routes a not-fit
      // press to panning with tapOn=false -- so tap-to-turn stays fit-only and
      // pinch-to-zoom (multi-pointer) is untouched.
      var w=window.innerWidth;
      if(e.clientX < w*0.4){ requestTurn('prev'); }
      else if(e.clientX > w*0.6){ requestTurn('next'); }
      else { var tc=document.querySelector('.tap-center'); if(tc) tc.click(); }
    }
    captured=false; captureDir=null;owner=null;
  }, true);

  document.addEventListener('lostpointercapture',function(e){
    if(!fixedMode() && tapOn && e.pointerId===pointerId)cancelReaderGesture();
  },true);
  window.addEventListener('resize',function(){if(!fixedMode())cancelReaderGesture();},true);
  ['kavi:layout','kavi:web-context','kavi:rust-request'].forEach(function(name){
    window.addEventListener(name,function(){if(owner || !fixedMode())cancelReaderGesture();});
  });
  document.addEventListener('visibilitychange',function(){
    if(!fixedMode() && document.visibilityState!=='visible')cancelReaderGesture();
  });

  // A touch pointer that lifts cleanly fires pointerup; but Chrome/WebView can
  // deliver ONLY pointerout/pointerleave for the SECOND finger of a pinch (its
  // pointerup is dropped), leaving it stuck in fixedPointers -> every later touch is
  // read as a 2-finger pinch -> nothing pans or turns and the reader freezes. MDN's
  // pinch-zoom guide handles up/cancel/out/leave identically; mirror that here so the
  // pointer is released no matter which event the engine sends. Touch/pen only: a
  // mouse has no implicit pointer capture, so its out/leave fire mid-drag.
  function fixedPointerGone(e){
    if(e.pointerType === 'mouse') return;
    if(!fixedMode() || !fixedPointers.has(e.pointerId)) return;
    fixedPointers.delete(e.pointerId);
    if(fixedPointers.size === 0){
      if(pinching){ endPinching(); }
      if(panning){ endPanning(); }
      pinching=false; panning=false; pinchGesture=false; pointerId=null;
    }
  }
  document.addEventListener('pointerout', fixedPointerGone, true);
  document.addEventListener('pointerleave', fixedPointerGone, true);

  document.addEventListener('click', function(e){
    if(e.target && e.target.closest && e.target.closest('#kavi-pages a')){ e.preventDefault(); }
  }, true);
})();
"
);

/// Debug-only JavaScript trace for fixed-layout pointer transitions.
#[cfg(all(debug_assertions, feature = "trace_logs"))]
pub const GESTURE_DEBUG_TRACE_JS: &str = r"
(function(){
  if(window.__kaviGestureTrace){ return; }
  window.__kaviGestureTrace=true;
  var lastMoveLog=0;

  function cacheState(){
    var cache=window.__kaviPdfCache;
    return cache && cache.state ? cache.state() : null;
  }
  function zoomState(){
    var zoom=window.__kaviPdfZoom || {};
    return {
      scale: zoom.scale,
      panX: zoom.panX,
      panY: zoom.panY,
      isFit: zoom.isFit ? zoom.isFit() : null,
      renderToken: zoom.renderToken
    };
  }
  function traceEvent(e){
    if(e.type === 'pointermove'){
      var now=(performance && performance.now) ? performance.now() : Date.now();
      if(now - lastMoveLog < 80){ return; }
      lastMoveLog=now;
    }
    var pages=document.getElementById('kavi-pages');
    if(!pages || pages.getAttribute('data-kavi-content') !== 'fixed'){
      return;
    }
    var payload={
      event:e.type,
      pointerId:e.pointerId,
      pointerType:e.pointerType,
      isPrimary:e.isPrimary,
      buttons:e.buttons,
      x:e.clientX,
      y:e.clientY,
      timeStamp:e.timeStamp,
      cache:cacheState(),
      zoom:zoomState()
    };
    var ring=window.__kaviGestureTraceLog || (window.__kaviGestureTraceLog=[]);
    ring.push(payload);
    if(ring.length > 240){ ring.shift(); }
    console.log('[kavi gesture] ' + JSON.stringify(payload));
  }
  ['pointerdown','pointermove','pointerup','pointercancel','pointerout','pointerleave'].forEach(function(name){
    document.addEventListener(name, traceEvent, true);
  });
})();
";
