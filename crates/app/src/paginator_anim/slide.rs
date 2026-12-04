//! Slide page-turn animation layer for the paged reader webview.

/// JavaScript slide animator for drag and tap page-turn requests.
///
/// The animator renders the target spread into a temporary `.kavi-prev` layer
/// via the exported paginator `fillPage` function, animates cloned visible and
/// target spreads with `translateX`, and commits only through `kaviNext` or
/// `kaviPrev` after the animation completes.
pub const SLIDE_JS: &str = r"
(function(){
  if(window.__kaviSlideLoaded) return;
  window.__kaviSlideLoaded = true;

  var active = null;
  var releaseThreshold = 0.18;
  // Release velocity (css-px/ms): a light flick along the drag direction commits
  // even below the distance threshold. Kept low so a gentle swipe suffices.
  var flickVelocity = 0.25;
  var finishMs = 205;
  var rollbackMs = 185;

  function pag(){ return window.__kaviPag || (window.__kaviPag = {}); }
  function pagesEl(){ return document.getElementById('kavi-pages'); }
  function normalDir(dir){
    if(dir === 'next' || dir === 'forward' || dir === 'fwd' || dir === 1){ return 'next'; }
    if(dir === 'prev' || dir === 'back' || dir === 'backward' || dir === -1){ return 'prev'; }
    return null;
  }
  function cols(P){ return P.columnCount ? P.columnCount() : 1; }
  function targetIndex(P, dir){ return P.targetIndex ? P.targetIndex(dir) : 0; }
  function canTurn(P, dir){ return !!(P.canTurn && P.canTurn(dir)); }
  function fallbackShouldTurn(g, dir, cancelled){
    if(cancelled || !g){ return false; }
    var dx = Math.abs((g.vec && g.vec.dx) || 0);
    var dy = Math.abs((g.vec && g.vec.dy) || 0);
    var vx = g.vx || 0;
    var flick = dir === 'next' ? (vx <= -flickVelocity) : (vx >= flickVelocity);
    return flick || (dx > 40 && dx > dy);
  }
  function rememberFixedFallback(P, dir){
    if(P.fixed && canTurn(P, dir)){ P.fixedDragFallback = dir; }
  }
  function clearFixedFallback(P, dir){
    if(P.fixed && (!dir || P.fixedDragFallback === dir)){ P.fixedDragFallback = null; }
  }
  function runFixedFallback(P, g, cancelled){
    var dir = normalDir(P.fixedDragFallback);
    clearFixedFallback(P, dir);
    if(dir && fallbackShouldTurn(g, dir, cancelled) && window.kaviRequestTurn){
      window.kaviRequestTurn(dir);
    }
  }
  function inPagedMode(){
    var pages = pagesEl();
    return !!(pages && pages.isConnected);
  }
  function modeAllowsSlide(P){
    return P.anim === 'Slide' || (P.anim === 'Curl' && (!window.__kaviCurlTurn || P.curlForceSlide));
  }
  function commitPage(dir, P){
    if(window.__kaviActiveModal?.blocked)return false;
    if(P.commit){ return P.commit(dir); }
    if(dir === 'next' && window.kaviNext){ window.kaviNext(); return true; }
    if(dir === 'prev' && window.kaviPrev){ window.kaviPrev(); return true; }
    return false;
  }
  function blankCol(P){
    var sz = P.size ? P.size() : {w:120, h:120};
    var col = document.createElement('div');
    col.className = 'kavi-col';
    col.style.width = sz.w + 'px';
    col.style.height = sz.h + 'px';
    return col;
  }
  function renderSpread(P, host, firstIdx){
    host.innerHTML = '';
    var count = cols(P), drawn = 0;
    for(var i = 0; i < count; i++){
      var pageIdx = firstIdx + i;
      if(!P.fillPage({host:host, pageIdx:pageIdx})){ break; }
      drawn++;
    }
    if(cols(P) > 1 && drawn === 1){ host.appendChild(blankCol(P)); }
    return drawn > 0;
  }
  function cleanup(st){
    if(!st){ return; }
    if(st.raf){ cancelAnimationFrame(st.raf); }
    if(st.overlay && st.overlay.parentNode){ st.overlay.parentNode.removeChild(st.overlay); }
    if(active === st){ active = null; }
    st.owner.slideActive = !!(active && active.owner===st.owner);
  }
  function applyProgress(st, progress){
    var p = Math.max(0, Math.min(1, progress || 0));
    st.progress = p;
    var sign = st.dir === 'next' ? -1 : 1;
    var currentX = sign * p * st.distance;
    var targetX = sign * (p - 1) * st.distance;
    st.current.style.transform = 'translate3d(' + currentX + 'px,0,0)';
    st.target.style.transform = 'translate3d(' + targetX + 'px,0,0)';
  }
  function easeOut(t){ return 1 - Math.pow(1 - t, 3); }
  // Terminal outcome of a slide for the turn id it claimed at start: committed
  // only when the visual completed AND the page cache accepted the commit;
  // otherwise cancelled (rollback, resize, interruption, refused commit).
  function settled(st, committed){
    if(st.turn && window.kaviTurnSettled){ window.kaviTurnSettled(st.turn, st.dir, committed); }
  }
  // Release the surfaces exactly once with the turn's terminal outcome.
  function release(st, ok){
    if(st.released){ return; }
    st.released = true;
    cleanup(st);
    if(!ok){
      var P = st.owner;
      if(P.cancelTurn){ P.cancelTurn(st.dir); }
    }
    settled(st, ok);
  }
  // A committed turn keeps its final surface until the page owner reports the
  // applied target spread and header (a boolean or its promise); an abort
  // during that wait only drops the visual, the outcome still settles it.
  function commitThen(st){
    // A released leaf still belongs to its original source until it settles.
    if(!st.owner.fixed && (pag()!==st.owner || !st.root.isConnected ||
      pagesEl()!==st.root || st.owner.rustEpoch!==st.epoch ||
      st.root.getAttribute('data-kavi-source')!==st.source ||
      st.owner.currentIndex()!==st.page)){release(st,false);return;}
    st.phase = 'commit';
    if(st.turn && window.kaviTurnCommitting)window.kaviTurnCommitting(st.turn);
    var outcome;
    try { outcome = commitPage(st.dir,st.owner); } catch (_) { outcome = false; }
    Promise.resolve(outcome).then(function(ok){ release(st, !!ok); }, function(){ release(st, false); });
  }
  function finish(st, commit){
    if(active !== st || st.released){ return; }
    clearFixedFallback(pag(), st.dir);
    if(st.phase === 'commit'){ cleanup(st); return; }
    if(!commit){ release(st, false); return; }
    commitThen(st);
  }

  function animateTo(st, target, duration, commit){
    if(st.raf){ cancelAnimationFrame(st.raf); }
    st.phase = 'settle';
    st.commitOnEnd = commit;
    st.targetProgress = target;
    var from = st.progress;
    var started = performance.now();
    function tick(now){
      if(active !== st){ return; }
      var elapsed = now - started;
      var t = duration <= 0 ? 1 : Math.min(1, elapsed / duration);
      applyProgress(st, from + (target - from) * easeOut(t));
      if(t < 1){
        st.raf = requestAnimationFrame(tick);
      } else {
        finish(st, commit);
      }
    }
    st.raf = requestAnimationFrame(tick);
  }
  function snapActive(){
    if(!active){ return; }
    var st = active;
    if(st.phase === 'commit'){ cleanup(st); return; }
    var commit = !!st.commitOnEnd;
    cleanup(st);
    if(!commit){ release(st, false); return; }
    commitThen(st);
  }

  function createOverlay(P, dir, drag){
    var pages = pagesEl();
    if(!pages || !P.fillPage || !P.isReady || !P.isReady() || !canTurn(P, dir)){ return null; }
    if(P.fixed && (!P.canStartDrag || !P.canStartDrag(dir))){ return null; }
    var box = pages.getBoundingClientRect();
    if(box.width <= 0 || box.height <= 0){ return null; }

    // Inner box holding the text columns, matched to #kavi-pages; the layer
    // around it fills the whole window and carries the sliding background.
    function makeContent(){
      var c = document.createElement('div');
      c.className = 'kavi-slide-content';
      c.style.left = box.left + 'px';
      c.style.top = box.top + 'px';
      c.style.width = box.width + 'px';
      c.style.height = box.height + 'px';
      return c;
    }

    var target = document.createElement('div');
    target.className = 'kavi-slide-layer kavi-prev';
    var targetContent = makeContent();
    target.appendChild(targetContent);

    var current = document.createElement('div');
    current.className = 'kavi-slide-layer kavi-current';
    var currentContent = makeContent();
    currentContent.innerHTML = pages.innerHTML;
    current.appendChild(currentContent);

    var t0 = performance.now();
    if(!renderSpread(P, targetContent, targetIndex(P, dir))){
      return null;
    }
    P.slideLastPrerenderMs = Math.round((performance.now() - t0) * 10) / 10;

    var overlay = document.createElement('div');
    overlay.className = 'kavi-slide-overlay ' + (cols(P) > 1 ? 'kavi-slide-two' : 'kavi-slide-one') + (P.fixed ? ' kavi-slide-fixed' : '');
    overlay.setAttribute('aria-hidden', 'true');
    overlay.style.fontSize = getComputedStyle(pages).fontSize;
    overlay.appendChild(target);
    overlay.appendChild(current);
    (pages.parentElement || document.body).appendChild(overlay);

    var st = {
      owner:P, root:pages, epoch:P.rustEpoch, source:pages.getAttribute('data-kavi-source'),
      page:P.currentIndex?P.currentIndex():0,
      dir: dir,
      overlay: overlay,
      current: current,
      target: target,
      distance: box.width,
      progress: 0,
      drag: drag,
      phase: drag ? 'drag' : 'auto',
      commitOnEnd: false,
      targetProgress: 0,
      raf: 0,
      turn: 0
    };
    active = st;
    P.slideActive = true;
    if(P.snapshotTransition){
      try {
        P.snapshotTransition(current, target, {dir: dir, currentIndex: P.currentIndex ? P.currentIndex() : 0, targetIndex: targetIndex(P, dir)}).catch(function(){});
      } catch (_) {}
    }
    applyProgress(st, 0);
    return st;
  }
  function start(dir, drag){
    if(window.__kaviActiveModal?.blocked)return false;
    dir = normalDir(dir);
    if(!dir || !inPagedMode()){ return false; }
    var P = pag();
    if(!modeAllowsSlide(P)){ return false; }
    if(active){ snapActive(); }
    var st = createOverlay(P, dir, drag);
    if(!st){ return false; }
    if(P.beginTurn && !P.beginTurn(dir)){
      cleanup(st);
      return false;
    }
    // Claim the pending fixed request (if any) for this visual; the id is
    // reported back with the terminal outcome.
    st.turn = window.kaviTurnBegin ? window.kaviTurnBegin(dir) : 0;
    clearFixedFallback(P, dir);
    if(!drag){ animateTo(st, 1, finishMs, true); }
    return true;
  }
  function followGesture(){
    if(window.__kaviActiveModal?.blocked)return;
    var P = pag(), g = P.gesture;
    if(!modeAllowsSlide(P) || !g || g.released || !g.dir){ return; }
    var dir = normalDir(g.dir);
    if(!dir){ return; }
    if(!active){
      if(!start(dir, true)){
        rememberFixedFallback(P, dir);
        return;
      }
    }
    if(!active || !active.drag || active.dir !== dir){ return; }
    applyProgress(active, g.progress);
  }
  function releaseGesture(cancelled){
    if(!active || !active.drag || active.phase !== 'drag'){ return; }
    var g = pag().gesture || {};
    var vx = g.vx || 0, dir = active.dir;
    if(g.grip){
      cancelled=cancelled || g.dir!==dir;
      applyProgress(active,g.progress);
    }
    // Commit if released past the threshold, or on a fast flick in the turn
    // direction. Nothing cancels a release that is already past the threshold.
    var flick = dir === 'next' ? (vx <= -flickVelocity) : (vx >= flickVelocity);
    var commit = !cancelled && (active.progress >= releaseThreshold || flick);
    animateTo(active, commit ? 1 : 0, commit ? finishMs : rollbackMs, commit);
  }

  // Abort the running slide without committing (reader replacement).
  window.__kaviSlideAbort = function(){ if(active){ finish(active, false); } };
  window.__kaviSlideTurn = function(dir){
    dir = normalDir(dir);
    if(!dir || !inPagedMode()){ return false; }
    var P = pag();
    if(!modeAllowsSlide(P)){ return false; }
    var g = P.gesture;
    if(active && active.drag && active.dir === dir && g && g.released){
      releaseGesture(!!g.cancelled);
      return true;
    }
    return start(dir, false);
  };

  // Finish a previous reflow settle before capturing the next page contact.
  // Fixed-layout keeps its existing cache-owned document ordering.
  window.addEventListener('pointerdown', function(e){
    if(window.__kaviActiveModal?.blocked)return;
    if(!pag().fixed && active && e.target && e.target.closest && e.target.closest('#kavi-pages'))snapActive();
  },true);
  document.addEventListener('pointerdown', function(e){
    if(window.__kaviActiveModal?.blocked)return;
    if(!pag().fixed)return;
    clearFixedFallback(pag());
    if(!active){ return; }
    if(e.target && e.target.closest && e.target.closest('#kavi-pages')){ snapActive(); }
  }, true);
  document.addEventListener('pointermove', function(){
    followGesture();
  }, true);
  document.addEventListener('pointerup', function(e){
    if(window.__kaviActiveModal?.blocked)return;
    var P = pag(), g = P.gesture, hadActive = !!active;
    if(!P.fixed && (!g || !g.released || g.pointer!==e.pointerId))return;
    var cancelled = !!(g && g.cancelled);
    releaseGesture(cancelled);
    if(!hadActive){ runFixedFallback(P, g, cancelled); }
  }, true);
  document.addEventListener('pointercancel', function(){
    clearFixedFallback(pag());
    releaseGesture(true);
  }, true);
  // Resize/orientation mid-turn: tear down the overlay AND cancel the turn before
  // the bridge's geometry observer re-renders (invalidateSize() -> clearCache()
  // revokes the cloned pages' blobs, which would otherwise flash a broken-image
  // frame in the live overlay). Capture phase runs synchronously on the resize
  // event; the ResizeObserver callback follows in the next layout pass.
  // finish(active,false) resets the cache turn state (cancelTurn) and clears the
  // fixed drag-fallback -- a bare overlay removal would leave the fixed reader stuck
  // in 'turning' (start() ran beginTurn), unlike curl which does not drive it.
  window.addEventListener('resize', function(){
    if(!active){ return; }
    finish(active, false);
    // cancelTurn -> endTurn re-prerenders the current page at the mid-resize size.
    // Invalidate immediately (AFTER finish, so it cancels those just-started renders
    // via a docGen bump + cancelEntry) -- their results then self-revoke through the
    // stale guard instead of one completing and being orphaned by the debounced
    // clearCache, whose revoke is skipped for the live page number. goto re-renders.
    if(window.__kaviPdfCache && window.__kaviPdfCache.invalidateSize){
      window.__kaviPdfCache.invalidateSize();
    }
  }, true);
})();
";
