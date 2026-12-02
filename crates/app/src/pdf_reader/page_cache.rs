//! JavaScript visual cache for animated fixed-layout `PDF` page turns.

/// JavaScript cache used by the fixed page-turn contract.
pub const PAGE_CACHE_JS: &str = r"
(function(){
  if (window.__kaviPdfCache && window.__kaviPdfCache.prepareTurn) {
    return;
  }

  var cache = Object.create(null);
  var docGen = 0;
  var tokenSeq = 0;
  var state = { mode: 'idle', dir: null, target: null };

  function bridge() { return window.__kaviPdfBridge || {}; }
  function renderer() { return window.__kaviPdfRender || {}; }
  function totalPages() { return (window.__kaviPdf && window.__kaviPdf.pageCount) || bridge().pageCount || 0; }
  function currentPage() { return bridge().currentPage || 1; }
  function pagesEl() {
    var pages = document.getElementById('kavi-pages');
    return pages && pages.getAttribute('data-kavi-content') === 'fixed' ? pages : null;
  }
  function column() {
    var pages = pagesEl();
    if (!pages) { return null; }
    var col = pages.querySelector('.kavi-col');
    if (!col) {
      col = document.createElement('div');
      col.className = 'kavi-col kavi-pdf-col';
      pages.textContent = '';
      pages.appendChild(col);
    }
    return col;
  }
  function hostSize() {
    var col = column();
    if (!col) { return { w: 0, h: 0, key: '0x0' }; }
    var box = col.getBoundingClientRect();
    var w = Math.max(1, Math.floor(col.clientWidth || box.width));
    var h = Math.max(1, Math.floor(col.clientHeight || box.height));
    return { w: w, h: h, key: w + 'x' + h + ':' + bridge().viewRevision };
  }
  function clamp(page) {
    var total = totalPages();
    var n = Math.max(1, Math.floor(Number(page) || 1));
    return total > 0 ? Math.min(n, total) : n;
  }
  function targetPage(dir) {
    var cur = currentPage();
    return clamp(dir === 'next' ? cur + 1 : cur - 1);
  }
  function clearTextSelection() {
    if (window.__kaviPdfText && window.__kaviPdfText.clear) {
      window.__kaviPdfText.clear();
    }
  }
  function disableTextSelection() {
    if (window.__kaviPdfText && window.__kaviPdfText.disable) {
      window.__kaviPdfText.disable();
    }
  }
  function zoomController() {
    return window.__kaviPdfZoom || {};
  }
  function zoomIsFit() {
    var zoom = zoomController();
    return !zoom.isFit || zoom.isFit();
  }
  function resetZoom() {
    var zoom = zoomController();
    if (zoom.reset) {
      zoom.reset();
    }
  }
  function canTurn(dir) {
    if (!zoomIsFit()) { return false; }
    // No live page yet (document still opening or replaced): there is nothing to
    // turn from, and a turn prepared now would target the wrong page.
    if (!bridge().currentPage) { return false; }
    var total = totalPages();
    var cur = currentPage();
    if (dir === 'next') { return !!(total && cur < total); }
    if (dir === 'prev') { return cur > 1; }
    return false;
  }
  function entryFor(page) {
    var key = String(page);
    cache[key] = cache[key] || { page: page, token: 0, ready: false, promise: null, renderTask: null };
    return cache[key];
  }
  function livePageIs(page) {
    return bridge().currentPage === page;
  }
  // Ownership probe for the bridge: true while any live cache entry still holds
  // this blob URL (a kept neighbour within current+-1). The bridge consults this
  // before revoking its outgoing active blob so it never frees a page the cache
  // will reuse for an instant turn-back.
  function ownsBlob(url) {
    if (!url) { return false; }
    return Object.keys(cache).some(function(key) {
      return cache[key] && cache[key].blobUrl === url;
    });
  }
  // `force` revokes even the live page's blob. Use it ONLY when the caller has
  // already swapped the live DOM node away from this entry's blob (adoptRendered,
  // after goto did col.replaceChildren). livePageIs() matches by page NUMBER, so
  // without force a fresh render that REPLACES a still-cached live page would
  // orphan (leak) the superseded blob instead of revoking it.
  function revokeEntry(entry, force) {
    if (entry && entry.blobUrl && (force || !livePageIs(entry.page))) {
      URL.revokeObjectURL(entry.blobUrl);
    }
    if (entry) { entry.blobUrl = null; }
  }
  function cancelEntry(entry) {
    if (!entry) { return; }
    entry.token += 1;
    entry.ready = false;
    if (entry.renderTask && entry.renderTask.cancel) {
      try { entry.renderTask.cancel(); } catch (_) {}
    }
    entry.renderTask = null;
  }
  function clearCache() {
    Object.keys(cache).forEach(function(key) {
      var entry = cache[key];
      cancelEntry(entry);
      revokeEntry(entry);
      delete cache[key];
    });
  }
  function isReady(entry) {
    return !!(entry && entry.ready && entry.node && entry.docGen === docGen && entry.sizeKey === hostSize().key);
  }
  function pruneAround(center) {
    var keep = Object.create(null);
    keep[String(center)] = true;
    keep[String(center - 1)] = true;
    keep[String(center + 1)] = true;
    if (state.mode === 'turning' && state.target) {
      keep[String(state.target)] = true;
    }
    Object.keys(cache).forEach(function(key) {
      if (keep[key]) { return; }
      var entry = cache[key];
      cancelEntry(entry);
      revokeEntry(entry);
      delete cache[key];
    });
  }
  function renderIntoCache(page) {
    page = clamp(page);
    if (!page || !renderer().renderPage || !column()) {
      return Promise.resolve(false);
    }
    var size = hostSize();
    var existing = cache[String(page)];
    if (isReady(existing)) {
      return Promise.resolve(true);
    }
    if (existing && existing.docGen === docGen && existing.sizeKey === size.key && existing.promise) {
      return existing.promise;
    }
    var entry = entryFor(page);
    cancelEntry(entry);
    revokeEntry(entry);
    var token = ++tokenSeq;
    entry.page = page;
    entry.token = token;
    entry.docGen = docGen;
    entry.sizeKey = size.key;
    entry.ready = false;
    var guard = {
      isCurrent: function() {
        return cache[String(page)] === entry && entry.token === token &&
          entry.docGen === docGen && entry.sizeKey === hostSize().key;
      },
      setRenderTask: function(task) { entry.renderTask = task; }
    };
    entry.promise = renderer().renderPage(page, guard, column()).then(function(result) {
      if (!result || !guard.isCurrent()) {
        if (result && result.blobUrl) { URL.revokeObjectURL(result.blobUrl); }
        if (cache[String(page)] === entry && entry.token === token) {
          entry.promise = null;
          entry.renderTask = null;
          entry.ready = false;
        }
        return false;
      }
      entry.node = result.node;
      entry.blobUrl = result.blobUrl;
      entry.hostWidth = result.hostWidth || size.w;
      entry.hostHeight = result.hostHeight || size.h;
      entry.renderTask = null;
      entry.promise = null;
      entry.ready = true;
      return true;
    }).catch(function() {
      if (cache[String(page)] === entry && entry.token === token) {
        entry.promise = null;
        entry.renderTask = null;
        entry.ready = false;
      }
      return false;
    });
    return entry.promise;
  }
  function prerenderAround(page) {
    page = clamp(page);
    pruneAround(page);
    if (state.mode !== 'idle') { return; }
    renderIntoCache(page);
    if (page > 1) { renderIntoCache(page - 1); }
    if (totalPages() && page < totalPages()) { renderIntoCache(page + 1); }
  }
  function fillPage(target) {
    var page = target && target.pageIdx;
    var host = target && target.host;
    var entry = cache[String(page)];
    if (!host || !isReady(entry)) { return false; }
    var size = hostSize();
    var col = document.createElement('div');
    col.className = 'kavi-col kavi-pdf-col';
    col.style.width = size.w + 'px';
    col.style.height = size.h + 'px';
    col.appendChild(entry.node.cloneNode(true));
    host.appendChild(col);
    return true;
  }
  function showFit(page) {
    page = clamp(page);
    var entry = cache[String(page)];
    if (!isReady(entry)) { return false; }
    var col = column();
    if (!col) { return false; }
    col.replaceChildren(entry.node.cloneNode(true));
    if (bridge().noteCachedLive) {
      bridge().noteCachedLive(page, entry.blobUrl, entry.hostWidth, entry.hostHeight);
    }
    return true;
  }
  function prepareTurn(dir) {
    if (state.mode === 'selecting' || state.mode === 'pinching' || state.mode === 'panning') {
      return Promise.resolve(false);
    }
    if (!zoomIsFit()) { return Promise.resolve(false); }
    if (!canTurn(dir)) { return Promise.resolve(false); }
    var target = targetPage(dir);
    if (state.mode === 'turning') {
      return Promise.resolve(state.dir === dir && state.target === target && isReady(cache[String(target)]));
    }
    return renderIntoCache(target).then(function(ok) { return !!ok; });
  }
  function canStartDrag(dir) {
    if (state.mode !== 'idle' || !zoomIsFit() || !canTurn(dir)) { return false; }
    return isReady(cache[String(targetPage(dir))]);
  }
  function beginTurn(dir) {
    if (state.mode === 'turning') {
      var target = targetPage(dir);
      if (!isReady(cache[String(target)])) { return false; }
      return state.dir === dir && state.target === target;
    }
    if (state.mode !== 'idle' || !zoomIsFit()) { return false; }
    var target = targetPage(dir);
    if (!isReady(cache[String(target)])) { return false; }
    state = { mode: 'turning', dir: dir, target: target };
    return true;
  }
  function endTurn() {
    if (state.mode === 'selecting') { return; }
    state = { mode: 'idle', dir: null, target: null };
    prerenderAround(currentPage());
  }
  function beginSelecting() {
    if (state.mode !== 'idle' || !zoomIsFit()) { return false; }
    state = { mode: 'selecting', dir: null, target: null };
    return true;
  }
  function endSelecting() {
    if (state.mode !== 'selecting') { return false; }
    state = { mode: 'idle', dir: null, target: null };
    prerenderAround(currentPage());
    return true;
  }
  function beginPinching() {
    if (state.mode !== 'idle') { return false; }
    state = { mode: 'pinching', dir: null, target: null };
    return true;
  }
  function endPinching() {
    if (state.mode !== 'pinching') { return false; }
    state = { mode: 'idle', dir: null, target: null };
    if (zoomIsFit()) { prerenderAround(currentPage()); }
    return true;
  }
  function beginPanning() {
    if (state.mode !== 'idle' || zoomIsFit()) { return false; }
    state = { mode: 'panning', dir: null, target: null };
    return true;
  }
  function endPanning() {
    if (state.mode !== 'panning') { return false; }
    state = { mode: 'idle', dir: null, target: null };
    if (zoomIsFit()) { prerenderAround(currentPage()); }
    return true;
  }
  function commit(dir) {
    if (state.mode === 'selecting' || state.mode === 'pinching' || state.mode === 'panning') {
      return false;
    }
    if (!zoomIsFit()) { return false; }
    if (!canTurn(dir)) { return false; }
    var target = targetPage(dir);
    var entry = cache[String(target)];
    if (!isReady(entry)) { return false; }
    if (state.mode === 'turning' && (state.dir !== dir || state.target !== target)) {
      return false;
    }
    var col = column();
    if (!col) { return false; }
    clearTextSelection();
    resetZoom();
    col.replaceChildren(entry.node.cloneNode(true));
    if (bridge().noteCachedLive) {
      bridge().noteCachedLive(target, entry.blobUrl, entry.hostWidth, entry.hostHeight);
    }
    state = { mode: 'idle', dir: null, target: null };
    // The committed absolute target goes to the fixed-request owner, which sends
    // {turn, target} to the native side and waits for the correlated reply.
    if (window.kaviFixedTurnCommitted) { window.kaviFixedTurnCommitted(dir, target); }
    prerenderAround(target);
    return true;
  }
  function adoptRendered(page, result) {
    if (!result || !result.node || !result.blobUrl) { return; }
    // A direct render (first page, restore, resize) replaced the live page under a
    // turn that was prepared from the previous one; that turn's target is stale.
    if (state.mode === 'turning' && state.target !== page) {
      state = { mode: 'idle', dir: null, target: null };
    }
    clearTextSelection();
    var entry = entryFor(page);
    cancelEntry(entry);
    // goto() already replaced the live DOM node with result.node, so this entry's
    // previous blob is off-screen: force-revoke it (livePageIs is still this page).
    revokeEntry(entry, true);
    entry.page = page;
    entry.docGen = docGen;
    entry.sizeKey = hostSize().key;
    entry.node = result.node.cloneNode(true);
    entry.blobUrl = result.blobUrl;
    entry.hostWidth = result.hostWidth;
    entry.hostHeight = result.hostHeight;
    entry.ready = true;
    prerenderAround(page);
  }
  function reset() {
    docGen += 1;
    state = { mode: 'idle', dir: null, target: null };
    resetZoom();
    clearTextSelection();
    disableTextSelection();
    clearCache();
  }
  function invalidateSize() {
    docGen += 1;
    state = { mode: 'idle', dir: null, target: null };
    resetZoom();
    clearTextSelection();
    clearCache();
  }

  window.__kaviPdfCache = {
    reset: reset,
    invalidateSize: invalidateSize,
    adoptRendered: adoptRendered,
    showFit: showFit,
    prerenderAround: prerenderAround,
    prepareTurn: prepareTurn,
    canStartDrag: canStartDrag,
    beginTurn: beginTurn,
    cancelTurn: endTurn,
    beginPinching: beginPinching,
    endPinching: endPinching,
    beginPanning: beginPanning,
    endPanning: endPanning,
    beginSelecting: beginSelecting,
    endSelecting: endSelecting,
    fillPage: fillPage,
    commit: commit,
    targetPage: targetPage,
    canTurn: canTurn,
    hasReady: function(page) { return isReady(cache[String(page)]); },
    ownsBlob: ownsBlob,
    state: function() { return { mode: state.mode, dir: state.dir, target: state.target }; }
  };
})();
";
