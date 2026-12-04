//! CSS 3D page-curl animation layer for the Android webview.

mod style;

pub use style::CURL_CSS;

/// JavaScript CSS 3D curl animator for live-DOM page turns.
///
/// The display stack renders full reader halves with the real reader background,
/// positions cloned `.kavi-col` content inside those halves, and commits only
/// through `kaviNext` or `kaviPrev` after the snap-forward transition completes.
pub const CURL_JS: &str = r#"
(function(){
  if(window.__kaviCssCurlLoaded) return;
  window.__kaviCssCurlLoaded = true;

  var active = null;
  var releaseThreshold = 0.5;
  // Release velocity (css-px/ms) above which a swipe commits regardless of how
  // far it dragged — a light, quick flick turns the page even before mid-window.
  // Kept low so a gentle swipe is enough; a slow deliberate drag (released near
  // zero velocity) still falls back to the mid-window distance threshold.
  var flickVelocity = 0.25;
  var finishMs = 300;
  var rollbackMs = 300;

  function pag(){ return window.__kaviPag || (window.__kaviPag = {}); }
  function pagesEl(){ return document.getElementById('kavi-pages'); }
  function readerEl(){ return document.querySelector('.reader') || document.body; }
  function normalDir(dir){
    if(dir === 'next' || dir === 'forward' || dir === 'fwd' || dir === 1){ return 'next'; }
    if(dir === 'prev' || dir === 'back' || dir === 'backward' || dir === -1){ return 'prev'; }
    return null;
  }
  function cols(P){ return P.columnCount ? P.columnCount() : 1; }
  function spreadStart(P){
    return P.spreadStart ? P.spreadStart() : 0;
  }
  function targetSpreadStart(P, dir){
    return P.targetIndex ? P.targetIndex(dir) : 0;
  }
  function drawablePage(P, pageIdx){ return !!(P.hasPage && P.hasPage(pageIdx)); }
  function canTurn(P, dir){
    return !!(P.canTurn && P.canTurn(dir));
  }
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
  function commitPage(dir, P){
    if(window.__kaviActiveModal?.blocked)return false;
    if(P.commit){ return P.commit(dir); }
    if(dir === 'next' && window.kaviNext){ window.kaviNext(); return true; }
    if(dir === 'prev' && window.kaviPrev){ window.kaviPrev(); return true; }
    return false;
  }
  function visibleCols(root){
    var out = [];
    if(!root){ return out; }
    for(var i = 0; i < root.children.length; i++){
      var child = root.children[i];
      if(child.classList && child.classList.contains('kavi-col')){ out.push(child); }
    }
    return out;
  }
  function readerTheme(reader){
    var cs = getComputedStyle(reader);
    return {
      bg: (cs.getPropertyValue('--content-bg') || cs.backgroundColor || '#ff00ff').trim(),
      fg: (cs.getPropertyValue('--content-fg') || cs.color || '#000').trim(),
      img: (cs.getPropertyValue('--bg-img') || 'none').trim() || 'none'
    };
  }
  function layoutFor(P){
    var reader = readerEl();
    var pages = pagesEl();
    if(!reader || !pages){ return null; }
    var readerBox = reader.getBoundingClientRect();
    if(readerBox.width <= 0 || readerBox.height <= 0){ return null; }
    var count = cols(P), halfWidth = count > 1 ? readerBox.width / 2 : readerBox.width;
    var halves = [];
    for(var i = 0; i < count; i++){
      halves.push({left:i * halfWidth, top:0, w:halfWidth, h:readerBox.height});
    }
    var columns = visibleCols(pages), colRects = [];
    for(var c = 0; c < count; c++){
      var col = columns[c];
      if(col){
        var r = col.getBoundingClientRect();
        colRects[c] = {left:r.left - readerBox.left, top:r.top - readerBox.top, w:r.width, h:r.height};
      } else if(P.size) {
        var sz = P.size();
        var half = halves[Math.min(c, halves.length - 1)];
        colRects[c] = {left:half.left, top:0, w:sz.w, h:sz.h};
      }
    }
    return {reader:reader, box:readerBox, halves:halves, colRects:colRects, theme:readerTheme(reader)};
  }
  function applyTheme(node, layout){
    node.style.setProperty('--kavi-flip-bg', layout.theme.bg);
    node.style.setProperty('--kavi-flip-fg', layout.theme.fg);
    node.style.setProperty('--kavi-flip-bg-img', layout.theme.img);
  }
  function sideName(side){ return side === 0 ? 'left' : 'right'; }
  function sideForPage(P, pageIdx){
    var count = cols(P);
    return count === 1 ? 0 : Math.abs(pageIdx % count);
  }
  function halfRect(layout, side){
    return layout.halves[Math.min(side, layout.halves.length - 1)] || layout.halves[0];
  }
  function colRect(layout, side){
    return layout.colRects[Math.min(side, layout.colRects.length - 1)] || layout.colRects[0] || halfRect(layout, side);
  }
  function makeHalf(layout, side, className){
    var rect = halfRect(layout, side);
    var half = document.createElement('div');
    half.className = className + ' kavi-flip-' + sideName(side);
    half.setAttribute('data-kavi-side', sideName(side));
    half.style.left = rect.left + 'px';
    half.style.top = rect.top + 'px';
    half.style.width = rect.w + 'px';
    half.style.height = rect.h + 'px';
    applyTheme(half, layout);
    return half;
  }
  function makeSlot(layout, side){
    var h = halfRect(layout, side);
    var r = colRect(layout, side);
    var slot = document.createElement('div');
    slot.className = 'kavi-flip-page-slot';
    slot.style.left = (r.left - h.left) + 'px';
    slot.style.top = (r.top - h.top) + 'px';
    slot.style.width = r.w + 'px';
    slot.style.height = r.h + 'px';
    return slot;
  }
  function blankCol(layout, side){
    var r = colRect(layout, side);
    var col = document.createElement('div');
    col.className = 'kavi-col';
    col.style.width = Math.max(1, r.w) + 'px';
    col.style.height = Math.max(1, r.h) + 'px';
    return col;
  }
  function sizeCol(col, layout, side){
    if(!col){ return; }
    var r = colRect(layout, side);
    col.style.width = r.w + 'px';
    col.style.height = r.h + 'px';
    col.style.maxWidth = 'none';
  }
  function cloneCol(col, layout, side){
    var clone = col ? col.cloneNode(true) : blankCol(layout, side);
    sizeCol(clone, layout, side);
    return clone;
  }
  function fillPageIntoSlot(P, slot, pageIdx, layout, side){
    if(drawablePage(P, pageIdx)){
      P.fillPage({host:slot, pageIdx:pageIdx});
      sizeCol(slot.lastElementChild, layout, side);
      return true;
    }
    slot.appendChild(blankCol(layout, side));
    return false;
  }
  function appendCurrentHalf(layer, liveCols, layout, pageIdx, skipSide){
    var side = sideForPage(pag(), pageIdx);
    if(side === skipSide){ return; }
    var half = makeHalf(layout, side, 'kavi-flip-half');
    var slot = makeSlot(layout, side);
    slot.appendChild(cloneCol(liveCols[side], layout, side));
    half.appendChild(slot);
    layer.appendChild(half);
  }
  function appendTargetHalf(P, layer, layout, pageIdx){
    var side = sideForPage(P, pageIdx);
    var half = makeHalf(layout, side, 'kavi-flip-half');
    var slot = makeSlot(layout, side);
    fillPageIntoSlot(P, slot, pageIdx, layout, side);
    half.appendChild(slot);
    layer.appendChild(half);
  }
  function renderCurrentSpread(P, layer, layout, liveCols, skipSide){
    layer.innerHTML = '';
    var start = spreadStart(P), count = cols(P);
    for(var i = 0; i < count; i++){ appendCurrentHalf(layer, liveCols, layout, start + i, skipSide); }
  }
  function renderTargetSpread(P, layer, layout, firstIdx){
    layer.innerHTML = '';
    var count = cols(P);
    for(var i = 0; i < count; i++){ appendTargetHalf(P, layer, layout, firstIdx + i); }
  }
  function findHalfCol(layer, side){
    var half = layer.querySelector('[data-kavi-side="' + sideName(side) + '"]');
    return half ? half.querySelector('.kavi-col') : null;
  }
  function makeFace(className, col, layout, contentSide){
    var face = document.createElement('div');
    face.className = className;
    applyTheme(face, layout);
    var slot = makeSlot(layout, contentSide);
    slot.appendChild(cloneCol(col, layout, contentSide));
    face.appendChild(slot);
    return face;
  }
  function leafSides(P, dir){
    if(cols(P) <= 1){ return {leaf:0, front:0, back:0}; }
    return dir === 'next' ? {leaf:1, front:1, back:0} : {leaf:0, front:0, back:1};
  }
  function positionShadows(st){
    var foldX = st.dir === 'next' ? st.rect.left : st.rect.left + st.rect.w;
    var spine = st.spineShadow;
    var leaf = st.leafShadow;
    if(spine){
      spine.style.top = st.rect.top + 'px';
      spine.style.height = st.rect.h + 'px';
      spine.style.left = (st.dir === 'next' ? foldX : foldX - 64) + 'px';
    }
    if(leaf){
      leaf.style.left = st.rect.left + 'px';
      leaf.style.top = st.rect.top + 'px';
      leaf.style.width = st.rect.w + 'px';
      leaf.style.height = st.rect.h + 'px';
    }
  }
  // Reflow starts flat at the actual grip. In a spread the grip travels to its
  // mirror across the spine; returning it outward rolls back this same leaf.
  // Fixed-layout keeps its existing full-window mapping.
  function dragProgress(st, g){
    var clientX=g.x;
    if(clientX == null){ return st.progress; }
    if(g.grip){
      var box=g.grip, origin=g.origin.x;
      var distance=st.dir==='next'?origin-clientX:clientX-origin;
      var extent=box.columns>1?2*Math.abs(origin-(box.left+box.width/2)):
        (st.dir==='next'?origin-box.left:box.left+box.width-origin);
      return Math.max(0,Math.min(1,distance/Math.max(1,extent)));
    }
    var rel = (clientX - st.readerLeft) / st.readerWidth;
    rel = Math.max(0, Math.min(1, rel));
    return st.dir === 'next' ? (1 - rel) : rel;
  }
  function applyProgress(st, rawProgress){
    var p = Math.max(0, Math.min(1, (rawProgress || 0) * st.progressScale));
    var angle = st.sign * p * 180;
    st.progress = p;
    st.leaf.style.transform = 'rotateY(' + angle + 'deg)';
    st.overlay.style.setProperty('--kavi-curl-progress', p.toFixed(4));
    st.overlay.style.setProperty('--kavi-curl-shadow-opacity', (Math.sin(p * Math.PI) * 0.38).toFixed(4));
    st.overlay.style.setProperty('--kavi-curl-gloss-opacity', (Math.sin(p * Math.PI) * 0.24).toFixed(4));
    st.overlay.style.setProperty('--kavi-curl-back-opacity', (p * 0.22).toFixed(4));
  }
  function cleanup(st){
    if(!st){ return; }
    if(st.animation){
      var anim = st.animation;
      st.animation = null;
      try { anim.cancel(); } catch (_) {}
    }
    if(st.overlay && st.overlay.parentNode){ st.overlay.parentNode.removeChild(st.overlay); }
    if(active === st){ active = null; }
    st.owner.curlActive = !!(active && active.owner===st.owner);
  }
  // Terminal outcome of a curl for the turn id it claimed at start: committed
  // only when the leaf finished its settle AND the page commit was accepted;
  // otherwise cancelled (rollback, interruption, resize, refused commit).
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

  // Settle the leaf to `target` with an owned Web Animations animation: its
  // `finished` promise is the completion, `cancel()` (cleanup) is the abort. A
  // zero-distance settle (already at the target angle) completes at once; the
  // duration and easing are the same as the former CSS transition.
  function settle(st, target, commit){
    if(active !== st){ return; }
    st.phase = 'settle';
    st.commitOnEnd = commit;
    var fromAngle = st.sign * st.progress * 180;
    var toProgress = Math.max(0, Math.min(1, target));
    var toAngle = st.sign * toProgress * 180;
    var duration = commit ? finishMs : rollbackMs;
    if(Math.abs(toAngle - fromAngle) < 0.01 || duration <= 0 || !st.leaf.animate){
      applyProgress(st, toProgress / st.progressScale);
      finish(st, commit);
      return;
    }
    var anim = st.leaf.animate(
      [{transform: 'rotateY(' + fromAngle + 'deg)'}, {transform: 'rotateY(' + toAngle + 'deg)'}],
      {duration: duration, easing: 'ease-out', fill: 'forwards'});
    st.animation = anim;
    // Drive the shadow/gloss variables from the animation's own progress so the
    // look matches the former transition frame for frame.
    function follow(){
      if(active !== st || st.animation !== anim){ return; }
      var t = anim.currentTime == null ? 0 : Math.min(1, anim.currentTime / duration);
      var eased = 1 - Math.pow(1 - t, 3);
      var p = Math.max(0, Math.min(1, (fromAngle + (toAngle - fromAngle) * eased) / (st.sign * 180)));
      st.overlay.style.setProperty('--kavi-curl-progress', p.toFixed(4));
      st.overlay.style.setProperty('--kavi-curl-shadow-opacity', (Math.sin(p * Math.PI) * 0.38).toFixed(4));
      st.overlay.style.setProperty('--kavi-curl-gloss-opacity', (Math.sin(p * Math.PI) * 0.24).toFixed(4));
      st.overlay.style.setProperty('--kavi-curl-back-opacity', (p * 0.22).toFixed(4));
      if(t < 1){ requestAnimationFrame(follow); }
    }
    requestAnimationFrame(follow);
    anim.finished.then(function(){
      if(active !== st || st.animation !== anim){ return; }
      st.animation = null;
      st.progress = toProgress;
      st.leaf.style.transform = 'rotateY(' + toAngle + 'deg)';
      try { anim.cancel(); } catch (_) {}
      finish(st, commit);
    }, function(){
      // Cancelled by cleanup(): the owner of that cleanup reports the outcome.
    });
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
    var layout = layoutFor(P);
    if(!layout || !layout.halves.length){ return null; }
    var liveCols = visibleCols(pages);
    var sides = leafSides(P, dir);
    var leafRect = halfRect(layout, sides.leaf);
    if(!leafRect || leafRect.w <= 0 || leafRect.h <= 0){ return null; }

    var targetStart = targetSpreadStart(P, dir);
    var target = document.createElement('div');
    target.className = 'kavi-flip-spread kavi-flip-next';
    var t0 = performance.now();
    renderTargetSpread(P, target, layout, targetStart);
    P.curlLastPrerenderMs = Math.round((performance.now() - t0) * 10) / 10;

    var current = document.createElement('div');
    current.className = 'kavi-flip-spread kavi-flip-current';
    renderCurrentSpread(P, current, layout, liveCols, sides.leaf);

    var targetBackPage = dir === 'next' ? targetStart : targetStart + cols(P) - 1;
    var frontPage = dir === 'next' ? spreadStart(P) + sides.front : spreadStart(P);
    var frontCol = liveCols[sideForPage(P, frontPage)];
    var backCol = findHalfCol(target, sideForPage(P, targetBackPage));
    var front = makeFace('kavi-flip-face kavi-flip-front', frontCol, layout, sides.front);
    var back = makeFace('kavi-flip-face kavi-flip-back', backCol, layout, sides.back);
    var gloss = document.createElement('div');
    gloss.className = 'kavi-curl-face-gloss';
    front.appendChild(gloss);
    var shade = document.createElement('div');
    shade.className = 'kavi-curl-face-shade';
    back.appendChild(shade);

    var leafWrap = document.createElement('div');
    leafWrap.className = 'kavi-flip-leaf-perspective';
    leafWrap.style.left = leafRect.left + 'px';
    leafWrap.style.top = leafRect.top + 'px';
    leafWrap.style.width = leafRect.w + 'px';
    leafWrap.style.height = leafRect.h + 'px';
    var leaf = document.createElement('div');
    leaf.className = 'kavi-flip-leaf';
    leaf.style.transformOrigin = dir === 'next' ? 'left center' : 'right center';
    leaf.appendChild(front);
    leaf.appendChild(back);
    leafWrap.appendChild(leaf);

    var spineShadow = document.createElement('div');
    spineShadow.className = 'kavi-curl-spine-shadow';
    var leafShadow = document.createElement('div');
    leafShadow.className = 'kavi-curl-leaf-shadow';

    var overlay = document.createElement('div');
    overlay.className = 'kavi-flip-stage '
      + (cols(P) > 1 ? 'kavi-flip-two ' : 'kavi-flip-one ')
      + 'kavi-curl-' + (dir === 'next' ? 'next' : 'prev');
    overlay.setAttribute('aria-hidden', 'true');
    overlay.style.left = layout.box.left + 'px';
    overlay.style.top = layout.box.top + 'px';
    overlay.style.width = layout.box.width + 'px';
    overlay.style.height = layout.box.height + 'px';
    overlay.style.fontSize = getComputedStyle(pages).fontSize;
    applyTheme(overlay, layout);
    overlay.appendChild(target);
    overlay.appendChild(current);
    overlay.appendChild(leafShadow);
    overlay.appendChild(leafWrap);
    overlay.appendChild(spineShadow);
    layout.reader.appendChild(overlay);

    var pageUnit = layout.box.width / cols(P);
    var st = {
      owner:P, root:pages, epoch:P.rustEpoch, source:pages.getAttribute('data-kavi-source'),
      page:P.currentIndex?P.currentIndex():0,
      dir: dir,
      overlay: overlay,
      leaf: leaf,
      spineShadow: spineShadow,
      leafShadow: leafShadow,
      rect: leafRect,
      sign: dir === 'next' ? -1 : 1,
      progress: 0,
      progressScale: Math.max(1, pageUnit / Math.max(1, leafRect.w)),
      // Window bounds (viewport px) for finger-anchored progress: the leaf angle
      // follows the absolute pointer position, not the distance dragged. The
      // hinge sits at the window centre in the two-page spread, so finger at
      // centre == 90deg (leaf upright on the spine) and finger past centre ==
      // leaf already on the far side (progress > 0.5).
      readerLeft: layout.box.left,
      readerWidth: Math.max(1, layout.box.width),
      drag: drag,
      phase: drag ? 'drag' : 'auto',
      commitOnEnd: false,
      animation: null,
      turn: 0
    };
    active = st;
    P.curlActive = true;
    P.curlLastFaces = {dir:dir, currentStart:spreadStart(P), targetStart:targetStart, front:frontPage, back:targetBackPage};
    positionShadows(st);
    applyProgress(st, 0);
    return st;
  }
  function start(dir, drag){
    if(window.__kaviActiveModal?.blocked)return false;
    dir = normalDir(dir);
    if(!dir || !inPagedMode()){ return false; }
    var P = pag();
    if(P.anim !== 'Curl'){ return false; }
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
    if(!drag){
      // Auto turn (tap/click): the settle animation starts from rotateY(0) with
      // explicit keyframes, so no forced reflow or extra frame is needed.
      settle(st, 1, true);
    }
    return true;
  }
  function followGesture(){
    if(window.__kaviActiveModal?.blocked)return;
    var P = pag(), g = P.gesture;
    if(P.anim !== 'Curl' || !g || g.released || !g.dir){ return; }
    var dir = normalDir(g.dir);
    if(!dir){ return; }
    if(!active){
      if(!start(dir, true)){
        rememberFixedFallback(P, dir);
        return;
      }
    }
    if(!active || !active.drag || active.dir !== dir || active.phase !== 'drag'){ return; }
    applyProgress(active, dragProgress(active, g));
  }
  function releaseGesture(cancelled){
    if(!active || !active.drag || active.phase !== 'drag'){ return; }
    var g = pag().gesture || {};
    var vx = g.vx || 0;
    var dir = active.dir;
    if(g.grip){
      cancelled=cancelled || g.dir!==dir;
      applyProgress(active,dragProgress(active,g));
    }
    // Commit rule: the leaf is past 90deg (progress >= 0.5, i.e. crossed the
    // window centre) when released -> it falls to the far side. A fast flick in
    // the turn direction also commits below that, for quick page-flips. Nothing
    // cancels a release that is already past the middle.
    var flick = dir === 'next' ? (vx <= -flickVelocity) : (vx >= flickVelocity);
    var commit = !cancelled && (active.progress >= releaseThreshold || flick);
    settle(active, commit ? 1 : 0, commit);
  }

  // Abort the running curl without committing (reader replacement).
  window.__kaviCurlAbort = function(){ if(active){ finish(active, false); } };
  window.__kaviCurlStart = function(dir){ return start(dir, true); };
  window.__kaviCurlFollow = followGesture;
  window.__kaviCurlRelease = function(cancelled){ releaseGesture(!!cancelled); return true; };
  window.__kaviCurlTurn = function(dir){
    dir = normalDir(dir);
    if(!dir || !inPagedMode() || pag().anim !== 'Curl'){ return false; }
    var g = pag().gesture;
    if(active && active.drag && active.dir === dir && g && g.released){
      releaseGesture(!!g.cancelled);
      return true;
    }
    return start(dir, false);
  };

  // Settle the previous reflow leaf before the document handler captures the
  // next contact's page. Fixed-layout retains its cache-owned event ordering.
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
  document.addEventListener('pointermove', function(){ followGesture(); }, true);
  document.addEventListener('pointerup', function(e){
    if(window.__kaviActiveModal?.blocked)return;
    var P = pag(), g = P.gesture, hadActive = !!active;
    if(!P.fixed && (!g || !g.released || g.pointer!==e.pointerId))return;
    var cancelled = !!(g && g.cancelled);
    releaseGesture(cancelled);
    if(!hadActive){ runFixedFallback(P, g, cancelled); }
  }, true);
  document.addEventListener('pointercancel', function(){ clearFixedFallback(pag()); releaseGesture(true); }, true);
  // Resize/orientation mid-turn: cancel this turn only (overlay removed, cache
  // turn state released, outcome reported as cancelled); nothing else is settled.
  window.addEventListener('resize', function(){ if(active){ finish(active, false); } }, true);
})();
"#;
