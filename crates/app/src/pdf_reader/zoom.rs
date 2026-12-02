//! Transient JavaScript zoom state for fixed-layout `PDF` pages.

/// JavaScript pinch-zoom and pan controller for fixed-layout `PDF` pages.
///
/// Freeze-avoidance model (the whole point): Chromium re-rasterises a script-driven
/// `transform: scale()` composited layer at the FINAL scale when a touch gesture ends.
/// For a full PDF page at 4x on a DPR-3 device that is a ~40 MP tile, which a weak
/// Mali GPU (`WebView` combined UI/render thread) takes ~1.5 s to raster -> the app
/// freezes AFTER the fingers lift. So: while the gesture is live we CSS-scale the fit
/// page (smooth, cheap GPU texture scale); the instant the gesture ENDS we drop that
/// scaled layer (`transform: none`) and show an UNTRANSFORMED, screen-sized canvas
/// tile of just the visible region -- first a blurry blit from the fit image
/// (synchronous, no flicker), then a crisp pdf.js render. No big scaled layer ever
/// survives a gesture end, so the re-raster never happens.
///
/// Presentation of the sharp tile is confirmed by the native visual-state adapter
/// (`visual_state.rs`, `VisualState.kt`): after the tile is inserted, JS asks the
/// native side for `WebView.postVisualStateCallback`, which fires once the `WebView`
/// has a frame containing that DOM ready to draw. Where the adapter is absent
/// (desktop) the request resolves immediately; there is no frame pump or deadline.
pub const ZOOM_JS: &str = r"
(function(){
  if (window.__kaviPdfZoom && window.__kaviPdfZoom.pinchStart) {
    return;
  }

  var zoom = window.__kaviPdfZoom = window.__kaviPdfZoom || {};
  var pinchDistance = 1;
  var pinchScale = 1;
  var pinchActive = false;
  var panStartX = 0;
  var panStartY = 0;
  var panBaseX = 0;
  var panBaseY = 0;
  var panPending = false;
  var panSettledX = 0;
  var panSettledY = 0;
  var renderToken = 0;
  var renderTask = null;

  zoom.scale = 1;
  zoom.panX = 0;
  zoom.panY = 0;
  zoom.renderToken = 0;

  function clampScale(value) {
    return Math.max(1, Math.min(4, Number(value) || 1));
  }

  function pagesEl() {
    var pages = document.getElementById('kavi-pages');
    return pages && pages.getAttribute('data-kavi-content') === 'fixed' ? pages : null;
  }

  function column() {
    var pages = pagesEl();
    return pages ? pages.querySelector('.kavi-col') : null;
  }

  function baseNode() {
    var col = column();
    return col ? col.querySelector('.kavi-pdf-page') : null;
  }

  function fitImg() {
    var b = baseNode();
    return b ? b.querySelector('.kavi-pdf-img') : null;
  }

  function currentPage() {
    return (window.__kaviPdfBridge && window.__kaviPdfBridge.currentPage) || 1;
  }

  function distance(x1, y1, x2, y2) {
    var dx = x2 - x1;
    var dy = y2 - y1;
    return Math.max(1, Math.sqrt(dx * dx + dy * dy));
  }

  function isFit() {
    return Math.abs(zoom.scale - 1) <= 0.01;
  }

  // The Android WebView's synchronous compositor can drop NeedsBeginFrames after a
  // gesture ends; a later DOM insertion of the sharp tile then does not restart it
  // and the screen keeps the old frame (a lost wakeup, proven by a perfetto + CDP
  // scheduler trace). `WebView.postVisualStateCallback` is the platform primitive
  // for exactly this: it schedules a frame for the current DOM state and reports
  // when that frame is ready to draw. The native adapter (visual_state.rs) exposes
  // it as `window.__kaviPdfVisualState.request(token)` and resolves it through
  // `window.__kaviPdfVisualState.settle(token)`.
  function requestVisualState(token) {
    var adapter = window.__kaviPdfVisualState;
    if (!adapter || !adapter.request) {
      return;
    }
    adapter.request(token, zoom.renderToken === token ? currentPage() : 0);
  }

  function cancelRender() {
    renderToken += 1;
    zoom.renderToken = renderToken;
    if (renderTask && renderTask.cancel) {
      try { renderTask.cancel(); } catch (_) {}
    }
    renderTask = null;
  }

  function removeTile() {
    var col = column();
    if (!col) {
      return;
    }
    var tile = col.querySelector('.kavi-pdf-zoomsharp');
    if (tile) {
      // Free the canvas backing store (width/height = 0) so zoom tiles do not pile up
      // GPU memory across repeated zooms and push the Mali into BAD ALLOC.
      try { tile.width = 0; tile.height = 0; } catch (_e) {}
      tile.remove();
    }
  }

  function clampPan() {
    var col = column();
    var node = baseNode();
    if (!col || !node) {
      zoom.panX = 0;
      zoom.panY = 0;
      return;
    }
    var colBox = col.getBoundingClientRect();
    var w = Math.max(1, node.offsetWidth || parseFloat(node.style.width) || 1);
    var h = Math.max(1, node.offsetHeight || parseFloat(node.style.height) || 1);
    var displayW = w * zoom.scale;
    var displayH = h * zoom.scale;
    var maxX = Math.max(0, (displayW - colBox.width) / 2);
    var maxY = Math.max(0, (displayH - colBox.height) / 2);
    zoom.panX = Math.max(-maxX, Math.min(maxX, zoom.panX));
    zoom.panY = Math.max(-maxY, Math.min(maxY, zoom.panY));
  }

  // Live preview WHILE a gesture is in progress: paint a BOUNDED screen tile (drawImage
  // from the fit image), NEVER CSS-scale the full page image. A CSS scale(4) on the
  // ~4 MP image makes the GPU allocate a ~256 MB texture -> Mali BAD ALLOC -> the frame
  // never renders -> hard freeze. The bounded tile keeps the texture ~1-2 MP at any zoom.
  function applyPreview() {
    var node = baseNode();
    var img = node ? node.querySelector('.kavi-pdf-img') : null;
    if (!node || !img) {
      return;
    }
    clampPan();
    node.classList.add('kavi-pdf-zoomed');
    img.style.transform = '';
    paintFitTile();
  }

  function resetImgTransform() {
    var node = baseNode();
    var img = node ? node.querySelector('.kavi-pdf-img') : null;
    if (img) {
      img.style.transform = '';
    }
  }

  function reapplyFind(page) {
    if (window.__kaviPdfFind && window.__kaviPdfFind.highlight) {
      window.__kaviPdfFind.highlight(null, page);
    }
  }

  // Geometry of the zoomed page inside the column window -- same as applyPreview's
  // transform (origin centre + translate pan), so the tile aligns with the preview.
  function placement() {
    var col = column();
    var b = baseNode();
    var box = col.getBoundingClientRect();
    var maxW = Math.max(1, Math.floor(box.width));
    var maxH = Math.max(1, Math.floor(box.height));
    var fitW = Math.max(1, b.offsetWidth || parseFloat(b.style.width) || maxW);
    var fitH = Math.max(1, b.offsetHeight || parseFloat(b.style.height) || maxH);
    var z = zoom.scale;
    return {
      maxW: maxW, maxH: maxH, fitW: fitW, fitH: fitH, z: z,
      tlX: maxW / 2 - fitW * z / 2 + zoom.panX,
      tlY: maxH / 2 - fitH * z / 2 + zoom.panY
    };
  }

  // Paint the visible zoomed region into a BOUNDED, reused, untransformed canvas via a
  // cheap drawImage from the fit image. The canvas is always screen-sized regardless of
  // zoom, so its GPU texture stays ~1-2 MP. This is the whole fix: we must NEVER
  // CSS-scale the ~4 MP full page image -- at 4x that is a ~64 MP / ~256 MB texture the
  // weak Mali GPU cannot allocate (logcat: BAD ALLOC from gles_texture_egl_image),
  // so the frame never renders and the app freezes. drawImage clips to the canvas, so a
  // huge dWidth costs nothing beyond the bounded canvas pixels.
  function paintFitTile() {
    var col = column();
    var base = baseNode();
    var img = base ? base.querySelector('.kavi-pdf-img') : null;
    if (!col || !base || !img) {
      return null;
    }
    var p = placement();
    var dpr = Math.min(window.devicePixelRatio || 1, 2);
    var canvas = col.querySelector('.kavi-pdf-zoomsharp');
    if (!canvas) {
      canvas = document.createElement('canvas');
      canvas.className = 'kavi-pdf-zoomsharp';
      col.appendChild(canvas);
    }
    var cw = Math.max(1, Math.floor(p.maxW * dpr));
    var ch = Math.max(1, Math.floor(p.maxH * dpr));
    if (canvas.width !== cw) { canvas.width = cw; }
    if (canvas.height !== ch) { canvas.height = ch; }
    canvas.style.width = p.maxW + 'px';
    canvas.style.height = p.maxH + 'px';
    var ctx = canvas.getContext('2d', { alpha: false });
    ctx.fillStyle = '#ffffff';
    ctx.fillRect(0, 0, cw, ch);
    if (img.complete && img.naturalWidth) {
      try { ctx.drawImage(img, p.tlX * dpr, p.tlY * dpr, p.fitW * p.z * dpr, p.fitH * p.z * dpr); } catch (_e) {}
    }
    panSettledX = zoom.panX;
    panSettledY = zoom.panY;
    return canvas;
  }

  // Gesture END: synchronously drop the scaled page layer and show an untransformed,
  // screen-sized tile (blurry blit from the fit image first); then a crisp render.
  // The sharp render starts from the gesture's own completion; a movement that
  // begins before it finishes cancels it through the render token.
  function settle() {
    var base = baseNode();
    if (!base) {
      return;
    }
    base.style.transform = '';
    resetImgTransform();
    // The bounded fit tile is already painted by applyPreview during the gesture; refresh
    // it at the final scale, then replace it with the sharp pdf.js render.
    if (!paintFitTile()) {
      return;
    }
    void renderSharp();
  }

  // Crisp visible-region render (capped DPR) replacing the blurry tile. Always an
  // untransformed, screen-sized canvas -- never a scaled full-page layer. Once the
  // tile is inserted, its presentation is requested from the native visual-state
  // adapter under the same render token; a newer render supersedes the request.
  async function renderSharp() {
    if (isFit()) {
      removeTile();
      return;
    }
    var renderer = window.__kaviPdfRender;
    var col = column();
    if (!renderer || !renderer.renderRegion || !col) {
      return;
    }
    var page = currentPage();
    var token = ++renderToken;
    zoom.renderToken = token;
    var sx = zoom.scale;
    var px = zoom.panX;
    var py = zoom.panY;
    var guard = {
      isCurrent: function() {
        return token === renderToken && zoom.scale === sx && zoom.panX === px && zoom.panY === py;
      },
      setRenderTask: function(task) { renderTask = task; }
    };
    var result = await renderer.renderRegion(page, guard, col, sx, px, py);
    if (!result || !guard.isCurrent()) {
      return;
    }
    removeTile();
    col.appendChild(result.canvas);
    renderTask = null;
    reapplyFind(page);
    requestVisualState(token);
  }

  function restoreFit() {
    cancelRender();
    removeTile();
    var page = currentPage();
    zoom.scale = 1;
    zoom.panX = 0;
    zoom.panY = 0;
    var base = baseNode();
    if (base) {
      base.style.transform = '';
      resetImgTransform();
      base.classList.remove('kavi-pdf-zoomed');
    }
    if (window.__kaviPdfCache && window.__kaviPdfCache.showFit) {
      window.__kaviPdfCache.showFit(page);
    }
    reapplyFind(page);
  }

  zoom.isFit = isFit;
  zoom.pinchStart = function(x1, y1, x2, y2) {
    pinchActive = true;
    cancelRender();
    removeTile();
    panPending = false;
    pinchDistance = distance(x1, y1, x2, y2);
    pinchScale = zoom.scale;
  };
  zoom.pinchMove = function(x1, y1, x2, y2) {
    if (!pinchActive) { return; }
    var ratio = distance(x1, y1, x2, y2) / pinchDistance;
    zoom.scale = clampScale(pinchScale * ratio);
    applyPreview();
  };
  zoom.pinchEnd = function() {
    if (!pinchActive) { return; }
    pinchActive = false;
    zoom.scale = clampScale(zoom.scale);
    clampPan();
    if (isFit()) {
      restoreFit();
    } else {
      settle();
    }
  };
  zoom.pinchCancel = function() {
    if (!pinchActive) { return; }
    pinchActive = false;
    cancelRender();
    if (isFit()) {
      restoreFit();
    } else {
      settle();
    }
  };
  zoom.panStart = function(x, y) {
    // State only -- do NOT touch the DOM, re-apply the scaled preview or cancel the
    // running sharp render here. The pinch->pan transition fires panStart on the
    // first finger-up, and a touch that never moves must keep the already-current
    // sharp render; cancellation happens on the first effective movement below.
    panStartX = x;
    panStartY = y;
    panBaseX = zoom.panX;
    panBaseY = zoom.panY;
    panPending = true;
  };
  zoom.panMove = function(x, y) {
    if (isFit()) {
      return;
    }
    if (panPending) {
      // Ignore lift jitter / a coalesced trailing move after the first finger-up.
      if (Math.abs(x - panStartX) < 6 && Math.abs(y - panStartY) < 6) {
        return;
      }
      panPending = false;
      // First effective movement: the current sharp tile no longer matches the
      // viewport, so an unfinished render for the old position is obsolete.
      cancelRender();
    }
    zoom.panX = panBaseX + x - panStartX;
    zoom.panY = panBaseY + y - panStartY;
    clampPan();
    // Repaint the bounded tile at the new pan via cheap drawImage -- no scaled layer to
    // translate (there is none now), and the full image is never scaled.
    paintFitTile();
  };
  zoom.panEnd = function() {
    if (panPending) {
      // No real pan happened (e.g. just the pinch release): the page is already
      // settled to an unscaled tile -- leave it, do NOT re-scale or re-settle.
      panPending = false;
      return;
    }
    clampPan();
    if (isFit()) {
      restoreFit();
    } else {
      settle();
    }
  };
  zoom.reset = function() {
    pinchActive = false;
    panPending = false;
    cancelRender();
    removeTile();
    zoom.scale = 1;
    zoom.panX = 0;
    zoom.panY = 0;
    var base = baseNode();
    if (base) {
      base.style.transform = '';
      resetImgTransform();
      base.classList.remove('kavi-pdf-zoomed');
    }
  };
  zoom.restoreFit = restoreFit;
})();
";
