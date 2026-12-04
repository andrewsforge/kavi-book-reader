//! Thin Rust helpers and JavaScript bridge for fixed-layout `PDF` rendering.

#[macro_use]
mod view_mode;
pub use view_mode::open_script;

#[cfg(all(debug_assertions, feature = "trace_logs"))]
macro_rules! geometry_trace {
    ($value:literal) => {
        concat!(
            "console.debug('[PDF geometry]', JSON.stringify(",
            $value,
            "));"
        )
    };
}
#[cfg(not(all(debug_assertions, feature = "trace_logs")))]
macro_rules! geometry_trace {
    ($value:literal) => {
        ""
    };
}

/// JavaScript bridge that owns DOM swapping but not the authoritative page index.
pub const BRIDGE_JS: &str = concat!(
    r"
(function(){
  if (window.__kaviPdfBridge && window.__kaviPdfBridge.goto) {
    return;
  }
  var bridge = window.__kaviPdfBridge = window.__kaviPdfBridge || {};
  var generation = 0;
  var documentSeq = 0;
  var activeBlobUrl = null;
  var pageCount = null;
  var geometry = null;
  var geometryPending = false;
  var observedPages = null;
  var geometryObserver = null;
  var geometryWaiter = null;
  var renderingToken = 0;
  bridge.currentPage = null;
  bridge.pageCount = null;
  bridge.renderedW = 0;
  bridge.renderedH = 0;
  bridge.documentSeq = 0;
  bridge.checkpointSettled = function(){ return renderingToken === 0 && !geometryPending; };
",
    view_mode_js!(),
    r"

  function revoke(url) {
    if (url) {
      URL.revokeObjectURL(url);
    }
  }
  // True while the page-cache still references this blob URL (a kept neighbour
  // within current+-1). Such a blob must NOT be revoked by the bridge: the cache
  // owns it and frees it in pruneAround once it leaves the keep window.
  function cacheOwnsBlob(url) {
    var c = window.__kaviPdfCache;
    return !!(url && c && c.ownsBlob && c.ownsBlob(url));
  }

  function columnSize(pages) {
    var cs = getComputedStyle(pages);
    var pl = parseFloat(cs.paddingLeft) || 0;
    var pr = parseFloat(cs.paddingRight) || 0;
    var pt = parseFloat(cs.paddingTop) || 0;
    var pb = parseFloat(cs.paddingBottom) || 0;
    return {
      width: pages.clientWidth - pl - pr,
      height: pages.clientHeight - pt - pb
    };
  }

  function ensureColumn() {
    var pages = document.getElementById('kavi-pages');
    if (!pages || pages.getAttribute('data-kavi-content') !== 'fixed') {
      return null;
    }
    var size = columnSize(pages);
    if (document.hidden || (window.KaviUiRotation && window.KaviUiRotation.isActive && !window.KaviUiRotation.isActive()) || !pages.getClientRects().length || size.width <= 0 || size.height <= 0) {
      return null;
    }
    var col = pages.querySelector('.kavi-col');
    if (!col) {
      pages.textContent = '';
      col = document.createElement('div');
      col.className = 'kavi-col kavi-pdf-col';
      pages.appendChild(col);
    }
    col.style.width = size.width + 'px';
    col.style.height = size.height + 'px';
    return col;
  }

  function clampPage(page) {
    var total = pageCount || (window.__kaviPdf && window.__kaviPdf.pageCount) || 0;
    var n = Math.max(1, Math.floor(Number(page) || 1));
    return total > 0 ? Math.min(n, total) : n;
  }

  function totalPages() {
    return pageCount || (window.__kaviPdf && window.__kaviPdf.pageCount) || null;
  }

  function currentMirrorPage() {
    return bridge.currentPage || 1;
  }

  function livePageNode(col) {
    var node = col && col.firstElementChild;
    return !!(node && node.isConnected && node.classList && node.classList.contains('kavi-pdf-page'));
  }

  function renderedSize(col) {
    var box = col.getBoundingClientRect();
    return { w: box.width, h: box.height };
  }

  function renderedSizeMatches(col) {
    var size = renderedSize(col);
    return bridge.renderedW === size.w && bridge.renderedH === size.h &&
      bridge.renderedView === bridge.viewRevision;
  }

  function fixedPagesElement() {
    var pages = document.getElementById('kavi-pages');
    return pages && pages.getAttribute('data-kavi-content') === 'fixed' ? pages : null;
  }

  // The live page is announced once its raster, decoded image and text layer are in
  // the DOM (goto) or a ready cached node was swapped in (noteCachedLive). Consumers
  // (find highlight, native first-render acknowledgement) subscribe to this event
  // and then check the identity they need; nothing polls for the page.
  function announcePage(page) {
    ",
    geometry_trace!("{state:'published',page:page,width:bridge.renderedW,height:bridge.renderedH}"),
    r"
    bridge.readySeq = (bridge.readySeq || 0) + 1;
    window.dispatchEvent(new CustomEvent('kavi:pdf-page-ready', { detail: {
      page: page, documentSeq: documentSeq, readySeq: bridge.readySeq,
      width: bridge.renderedW, height: bridge.renderedH
    } }));
  }

  // Geometry of the mounted fixed container. The observer keeps ONE latest request:
  // a change while a re-render runs is applied after it, an unchanged box reuses
  // the current page (goto's same-size check), and a hidden/zero box waits for the
  // next observed change instead of a timer.
  function geometryKey(pages) {
    var size = columnSize(pages);
    return size.width + 'x' + size.height + ':' + bridge.viewRevision;
  }
  function refreshGeometry() {
    if (geometryWaiter) {
      geometryWaiter();
      return;
    }
    if (renderingToken === generation) { return; }
    var pages = fixedPagesElement();
    if (!pages || !bridge.currentPage || !ensureColumn()) {
      return;
    }
    var key = geometryKey(pages);
    if (key === geometry) {
      return;
    }
    if (geometryPending) {
      return;
    }
    geometryPending = true;
    if (window.__kaviPdfCache && window.__kaviPdfCache.invalidateSize) {
      window.__kaviPdfCache.invalidateSize();
    }
    bridge.goto(bridge.currentPage).then(function() {
      geometryPending = false;
      refreshGeometry();
    }, function() {
      geometryPending = false;
    });
  }
  function observeGeometry() {
    var pages = fixedPagesElement();
    if (pages === observedPages) {
      return;
    }
    if (geometryObserver) {
      geometryObserver.disconnect();
    }
    observedPages = pages;
    if (!pages) {
      return;
    }
    geometryObserver = geometryObserver || new ResizeObserver(refreshGeometry);
    geometryObserver.observe(pages);
  }

  // Keep the caller's render promise pending until real geometry arrives.
  function waitForColumn(token) {
    observeGeometry();
    var col = ensureColumn();
    if (col || token !== generation) {
      return Promise.resolve(token === generation ? col : null);
    }
    ",
    geometry_trace!("{state:'waiting',generation:token}"),
    r"
    return new Promise(function(resolve) {
      var mutations = new MutationObserver(check);
      var owner = document.querySelector('.reader');
      function check() {
        observeGeometry();
        var pages = document.getElementById('kavi-pages');
        var current = token === generation && (!owner || owner.isConnected) &&
          !document.querySelector('.reader.welcome-screen, .reader.scroll') &&
          (!pages || pages.getAttribute('data-kavi-content') === 'fixed');
        var ready = current ? ensureColumn() : null;
        if (!ready && current) { return; }
        mutations.disconnect();
        if (geometryWaiter === check) { geometryWaiter = null; }
        ",
    geometry_trace!("{state:ready?'ready':'cancelled',generation:token}"),
    r"
        resolve(ready);
      }
      geometryWaiter = check;
      mutations.observe(document.documentElement, {
        childList: true, subtree: true, attributes: true,
        attributeFilter: ['style', 'class', 'hidden', 'data-kavi-content']
      });
      check();
    });
  }
  document.addEventListener('visibilitychange', refreshGeometry);
  window.addEventListener('kavi:window-state', refreshGeometry);

  function classifyOpenError(error) {
    var name = String((error && error.name) || '');
    var message = String((error && error.message) || error || '');
    if (name === 'PasswordException' || message.indexOf('PasswordException') >= 0) {
      return 'encrypted';
    }
    if (name === 'InvalidPDFException' || message.indexOf('Invalid PDF') >= 0) {
      return 'corrupt';
    }
    return 'unknown';
  }

  async function readMetadata(doc) {
    try {
      var meta = await doc.getMetadata();
      var info = meta && meta.info ? meta.info : {};
      return {
        title: String(info.Title || '').trim() || null,
        author: String(info.Author || '').trim() || null
      };
    } catch (_) {
      return { title: null, author: null };
    }
  }

  async function detectTextLayer(doc, count) {
    try {
      var limit = Math.min(5, Math.max(1, Number(count) || 1));
      for (var n = 1; n <= limit; n += 1) {
        var page = await doc.getPage(n);
        var text = await page.getTextContent();
        if (text && text.items && text.items.some(function(item) {
          return String(item.str || '').trim().length > 0;
        })) {
          return true;
        }
      }
      return false;
    } catch (_) {
      return false;
    }
  }

  function installContract() {
    window.__kaviPag = {
      fixed: true,
      two: false,
      anim: 'Instant',
      columnCount: function() { return 1; },
      currentIndex: function() { return currentMirrorPage() - 1; },
      targetIndex: function(dir) {
        return window.__kaviPdfCache && window.__kaviPdfCache.targetPage ?
          window.__kaviPdfCache.targetPage(dir) : currentMirrorPage();
      },
      isReady: function() { return !!(window.__kaviPdf && window.__kaviPdf.document); },
      size: function() {
        var col = ensureColumn();
        if (!col) {
          return { w: 0, h: 0 };
        }
        return renderedSize(col);
      },
      pageCount: function() { return totalPages(); },
      currentPages: function() {
        return { left: currentMirrorPage(), right: null, total: totalPages() };
      },
      canTurn: function(dir) {
        if (window.__kaviPdfCache && window.__kaviPdfCache.canTurn) {
          return window.__kaviPdfCache.canTurn(dir);
        }
        var total = totalPages();
        var page = currentMirrorPage();
        if (dir === 'next') {
          return !!(total && page < total);
        }
        if (dir === 'prev') {
          return page > 1;
        }
        return false;
      },
      canStartDrag: function(dir) {
        return !!(window.__kaviPdfCache && window.__kaviPdfCache.canStartDrag &&
          window.__kaviPdfCache.canStartDrag(dir));
      },
      hasPage: function(page) {
        return !!(window.__kaviPdfCache && window.__kaviPdfCache.hasReady &&
          window.__kaviPdfCache.hasReady(page));
      },
      prepareTurn: function(dir) {
        return window.__kaviPdfCache && window.__kaviPdfCache.prepareTurn ?
          window.__kaviPdfCache.prepareTurn(dir) : Promise.resolve(false);
      },
      fillPage: function(target) {
        return !!(window.__kaviPdfCache && window.__kaviPdfCache.fillPage &&
          window.__kaviPdfCache.fillPage(target));
      },
      commit: function(dir) {
        return !!(window.__kaviPdfCache && window.__kaviPdfCache.commit &&
          window.__kaviPdfCache.commit(dir));
      },
      beginTurn: function(dir) {
        return !!(window.__kaviPdfCache && window.__kaviPdfCache.beginTurn &&
          window.__kaviPdfCache.beginTurn(dir));
      },
      cancelTurn: function() {
        if (window.__kaviPdfCache && window.__kaviPdfCache.cancelTurn) {
          window.__kaviPdfCache.cancelTurn();
        }
      },
      goto: function(page) {
        if (bridge.goto) {
          void bridge.goto(page);
          return true;
        }
        return false;
      },
      gotoPage: function(page) {
        return this.goto(page);
      }
    };
    return window.__kaviPag;
  }

  bridge.installContract = installContract;

  bridge.isGeneration = function(token) {
    return token === generation;
  };
  bridge.classifyOpenError = classifyOpenError;

  bridge.open = async function(url, mode) {
    generation += 1;
    cancelPageRender();
    if (geometryWaiter) { geometryWaiter(); }
    documentSeq += 1;
    bridge.documentSeq = documentSeq;
    bridge.viewMode = mode === 'content' ? 'content' : 'full';
    bridge.viewRevision += 1;
    window.__kaviPdfBounds.reset(documentSeq);
    var seq = documentSeq;
    revoke(activeBlobUrl);
    activeBlobUrl = null;
    pageCount = null;
    geometry = null;
    bridge.currentPage = null;
    bridge.pageCount = null;
    bridge.renderedW = 0;
    bridge.renderedH = 0;
    var pages = document.getElementById('kavi-pages');
    if (pages && pages.getAttribute('data-kavi-content') === 'fixed') {
      pages.textContent = '';
    }
    var count = await window.__kaviPdf.open(url);
    if (seq !== documentSeq) {
      return { cancelled: true };
    }
    pageCount = count;
    bridge.pageCount = pageCount;
    var doc = window.__kaviPdf && window.__kaviPdf.document;
    var meta = doc ? await readMetadata(doc) : { title: null, author: null };
    var hasText = doc ? await detectTextLayer(doc, pageCount) : false;
    if (seq !== documentSeq) {
      return { cancelled: true };
    }
    if (window.__kaviPdf) {
      window.__kaviPdf.hasText = hasText;
      window.__kaviPdf.title = meta.title;
      window.__kaviPdf.author = meta.author;
    }
    if (window.__kaviPdfCache && window.__kaviPdfCache.reset) {
      window.__kaviPdfCache.reset();
    }
    if (window.__kaviPdfZoom && window.__kaviPdfZoom.reset) {
      window.__kaviPdfZoom.reset();
    }
    observeGeometry();
    return { pageCount: pageCount, title: meta.title, author: meta.author, hasText: hasText, documentSeq: seq };
  };

  bridge.goto = async function(page) {
    var target = clampPage(page), col = ensureColumn();
    if (col && bridge.currentPage === target && livePageNode(col) && renderedSizeMatches(col)) {
      return true;
    }
    var token = ++generation;
    cancelPageRender();
    renderingToken = token;
    if (geometryWaiter) { geometryWaiter(); }
    try {
    col = await waitForColumn(token);
    if (!col || token !== generation) {
      return false;
    }
    if (bridge.currentPage !== target && window.__kaviPdfZoom && window.__kaviPdfZoom.reset) {
      window.__kaviPdfZoom.reset();
    }
    if (bridge.currentPage === target && livePageNode(col) && renderedSizeMatches(col)) {
      return true;
    }
    var renderer = window.__kaviPdfRender;
    if (!renderer || !renderer.renderPage) {
      return false;
    }
    var pages, key, result;
    do {
      pages = fixedPagesElement();
      key = pages ? geometryKey(pages) : null;
      result = await renderer.renderPage(target, {
        isCurrent: function() { return token === generation; },
        setRenderTask: function(task) { pageRenderTask = task; }
      }, col);
      // Inactivity suspends presentation, not ownership of the completed raster.
      var readyCol = await waitForColumn(token);
      if (!readyCol || token !== generation) {
        if (result && result.blobUrl) { revoke(result.blobUrl); }
        return false;
      }
      if (pages === fixedPagesElement() && readyCol === col && geometryKey(pages) === key) {
        break;
      }
      if (result && result.blobUrl) { revoke(result.blobUrl); }
      col = readyCol;
    } while (col && token === generation);
    if (!col || !result || token !== generation) { return false; }
    col.replaceChildren(result.node);
    geometry = key;
    // Revoke the previous active blob ONLY if the page-cache no longer owns it.
    // The whole page (text included) is one blob-backed raster img; a kept
    // neighbour (current+-1) is still cache-owned for instant turn-back, and
    // revoking it blanked that page (broken-image icon) when revisited. But a
    // same-page resize re-render orphans the old blob (its cache entry was
    // cleared by invalidateSize), so it must still be freed here to avoid a leak.
    if (activeBlobUrl && activeBlobUrl !== result.blobUrl && !cacheOwnsBlob(activeBlobUrl)) {
      revoke(activeBlobUrl);
    }
    activeBlobUrl = result.blobUrl;
    bridge.currentPage = target;
    bridge.renderedW = result.hostWidth || renderedSize(col).w;
    bridge.renderedH = result.hostHeight || renderedSize(col).h;
    bridge.renderedView = bridge.viewRevision;
    if (window.__kaviPdfCache && window.__kaviPdfCache.adoptRendered) {
      window.__kaviPdfCache.adoptRendered(target, result);
    }
    announcePage(target);
    return true;
    } finally {
      if (renderingToken === token) { renderingToken = 0; }
    }
  };

  bridge.noteCachedLive = function(page, blobUrl, width, height) {
    // Same ownership rule as goto(): only revoke the outgoing active blob if the
    // page-cache no longer owns it. In a normal cached turn the outgoing page is a
    // kept neighbour (current+-1) the cache still owns, so it is preserved here and
    // pruneAround frees it later -- revoking it blanked the page on turn-back.
    if (activeBlobUrl && activeBlobUrl !== blobUrl && !cacheOwnsBlob(activeBlobUrl)) {
      revoke(activeBlobUrl);
    }
    activeBlobUrl = blobUrl || null;
    bridge.currentPage = clampPage(page);
    bridge.renderedW = width || 0;
    bridge.renderedH = height || 0;
    bridge.renderedView = bridge.viewRevision;
    var pages = fixedPagesElement();
    geometry = pages ? geometryKey(pages) : null;
    announcePage(bridge.currentPage);
  };

  bridge.reset = function() {
    generation += 1;
    cancelPageRender();
    if (geometryWaiter) { geometryWaiter(); }
    documentSeq += 1;
    bridge.documentSeq = documentSeq;
    window.__kaviPdfBounds.reset(documentSeq);
    revoke(activeBlobUrl);
    activeBlobUrl = null;
    pageCount = null;
    geometry = null;
    bridge.currentPage = null;
    bridge.pageCount = null;
    bridge.renderedW = 0;
    bridge.renderedH = 0;
    if (window.__kaviPdfCache && window.__kaviPdfCache.reset) {
      window.__kaviPdfCache.reset();
    }
    if (window.__kaviPdfZoom && window.__kaviPdfZoom.reset) {
      window.__kaviPdfZoom.reset();
    }
    var pages = document.getElementById('kavi-pages');
    if (pages && pages.getAttribute('data-kavi-content') === 'fixed') {
      pages.textContent = '';
    }
  };
})();
"
);

/// Normalize a fixed-layout page to `1..=page_count` when a count is known.
#[must_use]
pub const fn normalize_page(page: u32, page_count: Option<u32>) -> u32 {
    let page = if page == 0 { 1 } else { page };
    match page_count {
        Some(total) if total > 0 && page > total => total,
        _ => page,
    }
}

/// Build the JavaScript request that renders the Rust-selected fixed page.
#[must_use]
pub fn goto_script(page: u32) -> String {
    format!(
        "
(async function(){{
  try {{
    if (window.__kaviPdfBridge) {{
      await window.__kaviPdfBridge.goto({page});
    }}
  }} catch (e) {{
    console.error('PDF goto failed', e);
  }}
}})();
"
    )
}

/// Build the one-shot operation that renders the first page of the document whose
/// bridge sequence is `document_seq` and returns `{rendered: page}`,
/// `{cancelled: true}` (another document replaced it or the bridge rejected the
/// render) or `{error: text}`; observed through `Eval::join`.
#[must_use]
pub fn first_render_script(page: u32, document_seq: u64) -> String {
    format!(
        "window.__kaviPdfRenderChannel = dioxus;
var bridge = window.__kaviPdfBridge;
if (!bridge || bridge.documentSeq !== {document_seq}) {{ return {{ cancelled: true }}; }}
try {{
  var ok = await bridge.goto({page});
  if (bridge.documentSeq !== {document_seq}) {{ return {{ cancelled: true }}; }}
  return ok ? {{ rendered: bridge.currentPage }} : {{ cancelled: true }};
}} catch (e) {{
  return {{ error: String((e && e.name) || '?') + ': ' + String((e && e.message) || e) }};
}}"
    )
}

/// Build the JavaScript request that installs the fixed page-turn contract.
#[must_use]
pub const fn install_contract_script() -> &'static str {
    "window.__kaviPdfBridge && window.__kaviPdfBridge.installContract && window.__kaviPdfBridge.installContract();"
}
