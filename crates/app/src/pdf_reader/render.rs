//! JavaScript renderer for immutable `PDF` page DOM.

/// JavaScript that renders a `PDF` page into a detached blob image plus text layer.
pub const RENDER_JS: &str = concat!(
    r"
(function(){
  if (window.__kaviPdfRender && window.__kaviPdfRender.renderPage) {
    return;
  }
  function isBridgeGeneration(generation) {
    return window.__kaviPdfBridge &&
      window.__kaviPdfBridge.isGeneration &&
      window.__kaviPdfBridge.isGeneration(generation);
  }

  function renderGuard(generationOrGuard) {
    if (generationOrGuard && typeof generationOrGuard === 'object') {
      return generationOrGuard;
    }
    return {
      isCurrent: function() { return isBridgeGeneration(generationOrGuard); },
      setRenderTask: function() {}
    };
  }

  function canvasToBlob(canvas) {
    return new Promise(function(resolve, reject) {
      canvas.toBlob(function(blob) {
        if (blob) {
          resolve(blob);
        } else {
          reject(new Error('PDF canvas did not produce a blob'));
        }
      // JPEG (q0.95): a PNG encode of the 4 MP canvas is too slow on a real device,
      // so the +-1 prerender could not keep up with fast tapping and tap-to-turn
      // stalled. Fast page-turning is the hard requirement; q0.95 keeps text legible
      // (a crisp PNG re-render of the SETTLED page is a separate follow-up).
      }, 'image/jpeg', 0.95);
    });
  }

  function decodeImage(img) {
    if (img.decode) {
      return img.decode();
    }
    return new Promise(function(resolve, reject) {
      img.onload = resolve;
      img.onerror = reject;
    });
  }

  function effectiveDprFor(viewport, requestedDpr) {
    // Hard cap on the rasterised page. A portrait page on a high-DPR tablet (DPR
    // 2-2.5) would otherwise be ~8-10 MP -> ~40 MB decoded per <img>, x3 cached
    // (current +-1) -> the device runs out of memory and freezes after a couple of
    // turns. 4 MP keeps each page ~16 MB and renders far faster; pinch-zoom still
    // re-renders sharper on demand. Desktop pages are small, so this never bites.
    var maxPixels = 4000000;
    var cssPixels = Math.max(1, viewport.width * viewport.height);
    var pixelLimited = Math.sqrt(maxPixels / cssPixels);
    return Math.min(requestedDpr, pixelLimited);
  }

  async function renderPage(pageNum, generation, host, zoomScale) {
",
    pdf_timer!(),
    r"
    var guard = renderGuard(generation);
    var pdf = window.__kaviPdf || {};
    var doc = pdf.document;
    var lib = pdf.lib;
    if (!doc || !lib || !lib.TextLayer || !host) {
      return null;
    }

    var box = host.getBoundingClientRect();
    var maxW = box.width;
    var maxH = box.height;
    if (document.hidden || !host.isConnected || maxW <= 0 || maxH <= 0) {
      return null;
    }
    var page = await doc.getPage(pageNum);
    if (!guard.isCurrent()) {
      return null;
    }

    var canvas = null, blobUrl = null, transferred = false;
    try {
    var rect = await window.__kaviPdfBounds.get(page, guard);
    if (!rect || !guard.isCurrent()) { return null; }
    var g = window.__kaviPdfGeometry.fit(page, rect, maxW, maxH);
",
    pdf_observe!("bounds"),
    r"
    var fitScale = g.scale;
    var requestedZoom = Math.max(1, Number(zoomScale) || 1);
    var scale = fitScale * requestedZoom;
    g.width *= requestedZoom; g.height *= requestedZoom; g.scale = scale;
    var viewport = page.getViewport({ scale: scale });
    var requestedDpr = pdf.devicePixelRatio ? pdf.devicePixelRatio() :
      Math.min(window.devicePixelRatio || 1, pdf.maxDpr || 3);
    var dpr = effectiveDprFor(g, requestedDpr);
    var renderViewport = page.getViewport({ scale: scale * dpr,
      offsetX: -g.x * scale * dpr, offsetY: -g.y * scale * dpr });
    canvas = document.createElement('canvas');
    canvas.width = Math.max(1, Math.floor(g.width * dpr));
    canvas.height = Math.max(1, Math.floor(g.height * dpr));
    var ctx = canvas.getContext('2d', { alpha: false });
    var renderTask = page.render({
      canvasContext: ctx,
      viewport: renderViewport,
      background: '#ffffff'
    });
    guard.setRenderTask(renderTask);
    await renderTask.promise;
    if (!guard.isCurrent()) {
      return null;
    }

    var blob = await canvasToBlob(canvas);
    blobUrl = URL.createObjectURL(blob);
    var img = document.createElement('img');
    img.className = 'kavi-pdf-img';
    img.src = blobUrl;
    img.decoding = 'async';
    canvas.width = 0; canvas.height = 0;
    img.style.width = g.width + 'px';
    img.style.height = g.height + 'px';
    try {
      await decodeImage(img);
    } catch (e) {
      URL.revokeObjectURL(blobUrl);
      throw e;
    }
    if (!guard.isCurrent()) {
      URL.revokeObjectURL(blobUrl);
      return null;
    }

    var textContent = await page.getTextContent();
    if (!guard.isCurrent()) {
      URL.revokeObjectURL(blobUrl);
      return null;
    }
    var textLayer = document.createElement('div');
    textLayer.className = 'textLayer kavi-pdf-textLayer';
    window.__kaviPdfGeometry.textLayer(page, g, textLayer);
    var layer = new lib.TextLayer({
      textContentSource: textContent,
      container: textLayer,
      viewport: viewport
    });
    await layer.render();
    // PDF.js setLayerDimensions may use unsupported CSS round(); retain explicit sizes.
    window.__kaviPdfGeometry.textLayer(page, g, textLayer);
    if (!guard.isCurrent()) {
      URL.revokeObjectURL(blobUrl);
      return null;
    }

    var node = document.createElement('div');
    node.className = 'kavi-pdf-page';
    node.style.width = g.width + 'px';
    node.style.height = g.height + 'px';
    node.dataset.pdfBounds = JSON.stringify(rect);
    node.appendChild(img);
    node.appendChild(textLayer);
",
    pdf_observe!("render"),
    r"
    // The rasterised <img> + text layer are now standalone; free the parsed page
    // so pdf.js does not retain several MB of operator/font data per cached page
    // (a documented mobile memory win). A later re-render (zoom) re-fetches it.
    transferred = true;
    return { node: node, blobUrl: blobUrl, page: pageNum, hostWidth: maxW, hostHeight: maxH };
    } finally {
      if (canvas) { canvas.width = 0; canvas.height = 0; }
      if (blobUrl && !transferred) { URL.revokeObjectURL(blobUrl); }
      page.cleanup();
    }
  }

  // Render ONLY the on-screen window of a zoomed page into a HOST-sized canvas.
  // Rendering the whole page at the zoom scale builds a giant compositor layer (a
  // full page at 4x on a DPR-3 screen is hundreds of MB of GPU memory) and freezes
  // the device. Here the canvas is bounded to the host box regardless of zoom -- the
  // gallery / OpenSeadragon 'draw only the visible tile' approach. panX/panY are
  // the CSS translate of the page (matching applyTransform() in zoom.js); the page is
  // drawn at the zoom scale, offset so its on-screen window lands in the canvas. No
  // text layer: selection is a fit-only feature, and it is the heaviest part to skip.
  async function renderRegion(pageNum, generation, host, zoomScale, panX, panY) {
    var guard = renderGuard(generation);
    var pdf = window.__kaviPdf || {};
    var doc = pdf.document;
    var lib = pdf.lib;
    if (!doc || !lib || !host) {
      return null;
    }
    var box = host.getBoundingClientRect();
    var maxW = box.width;
    var maxH = box.height;
    if (document.hidden || !host.isConnected || maxW <= 0 || maxH <= 0) {
      return null;
    }
    var page = await doc.getPage(pageNum);
    if (!guard.isCurrent()) {
      return null;
    }
    var canvas = null, transferred = false;
    try {
    var rect = await window.__kaviPdfBounds.get(page, guard);
    if (!rect || !guard.isCurrent()) { return null; }
    var g = window.__kaviPdfGeometry.fit(page, rect, maxW, maxH);
    var fitScale = g.scale;
    var zoom = Math.max(1, Number(zoomScale) || 1);
    var scale = fitScale * zoom;
    var zoomW = g.width * zoom;
    var zoomH = g.height * zoom;
    // Top-left of the zoomed page inside the host window: transform-origin is the
    // centre, then the CSS translate (pan) is applied -- same geometry as the live
    // preview, so the sharp overlay lines up pixel-for-pixel with what was on screen.
    var tlX = maxW / 2 - zoomW / 2 + (Number(panX) || 0);
    var tlY = maxH / 2 - zoomH / 2 + (Number(panY) || 0);
    var requestedDpr = pdf.devicePixelRatio ? pdf.devicePixelRatio() :
      Math.min(window.devicePixelRatio || 1, pdf.maxDpr || 3);
    // Cap the zoom tile to DPR 1.5: at DPR 3 a screen-sized tile is still ~40 MP and
    // can choke a weak GPU. The tile is bounded to the host box, so 1.5 keeps it light
    // while staying far sharper than the CSS-scaled preview it replaces.
    var dpr = Math.min(1.5, effectiveDprFor({ width: maxW, height: maxH }, requestedDpr));
    canvas = document.createElement('canvas');
    canvas.width = Math.max(1, Math.floor(maxW * dpr));
    canvas.height = Math.max(1, Math.floor(maxH * dpr));
    var ctx = canvas.getContext('2d', { alpha: false });
    ctx.fillStyle = '#ffffff';
    ctx.fillRect(0, 0, canvas.width, canvas.height);
    // Clip to the enlarged content rectangle, not the discarded source-paper margins.
    ctx.save(); ctx.beginPath(); ctx.rect(tlX*dpr,tlY*dpr,zoomW*dpr,zoomH*dpr); ctx.clip();
    var viewport = page.getViewport({ scale: scale,
      offsetX: tlX - g.x*scale, offsetY: tlY - g.y*scale });
    var renderTask = page.render({
      canvasContext: ctx,
      viewport: viewport,
      transform: dpr !== 1 ? [dpr, 0, 0, dpr, 0, 0] : null,
      background: '#ffffff'
    });
    guard.setRenderTask(renderTask);
    await renderTask.promise;
    ctx.restore();
    if (!guard.isCurrent()) {
      return null;
    }
    // Free the parsed page operator list/fonts immediately; a later pan re-fetches.
    canvas.className = 'kavi-pdf-zoomsharp';
    canvas.style.width = maxW + 'px';
    canvas.style.height = maxH + 'px';
    transferred = true;
    return { canvas: canvas, page: pageNum };
    } finally {
      if (canvas && !transferred) { canvas.width = 0; canvas.height = 0; }
      page.cleanup();
    }
  }

  window.__kaviPdfRender = window.__kaviPdfRender || {};
  window.__kaviPdfRender.renderPage = renderPage;
  window.__kaviPdfRender.renderRegion = renderRegion;
})();
"
);
