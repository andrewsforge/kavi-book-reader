//! JavaScript search glue for fixed-layout `PDF` pages.

use serde::Deserialize;

/// JavaScript find engine for fixed-layout `PDF` documents.
pub const FIND_JS: &str = r"
(function(){
  if (window.__kaviPdfFind && window.__kaviPdfFind.search) {
    return;
  }

  var generation = 0;
  var highlightGeneration = 0;
  var pendingHighlight = null;
  var matches = [];
  var current = -1;
  var lastQuery = '';

  function fixedPages() {
    var pages = document.getElementById('kavi-pages');
    return pages && pages.getAttribute('data-kavi-content') === 'fixed' ? pages : null;
  }

  function textLayer() {
    var pages = fixedPages();
    return pages ? pages.querySelector('.kavi-pdf-textLayer') : null;
  }

  function normalizeQuery(query) {
    return String(query || '').trim();
  }

  function lower(text) {
    return String(text || '').toLocaleLowerCase();
  }

  function currentPage() {
    return current >= 0 && matches[current] ? matches[current].page : null;
  }

  function currentIndex() {
    return current >= 0 ? current + 1 : 0;
  }

  function snapshot(done) {
    return { count: matches.length, current: currentIndex(), page: currentPage(), done: !!done };
  }

  function emit(report, done) {
    if (report) {
      report(snapshot(done));
    }
  }

  function occurrences(text, query) {
    var out = [];
    var pos = 0;
    var step = Math.max(1, query.length);
    while (query && pos <= text.length) {
      var found = text.indexOf(query, pos);
      if (found < 0) {
        break;
      }
      out.push(found);
      pos = found + step;
    }
    return out;
  }

  function clearHighlight() {
    var pages = fixedPages();
    if (!pages) {
      return;
    }
    pages.querySelectorAll('.kavi-pdf-find-hit, .kavi-pdf-find-current').forEach(function(node) {
      node.classList.remove('kavi-pdf-find-hit');
      node.classList.remove('kavi-pdf-find-current');
    });
  }

  async function search(query, report) {
    var q = normalizeQuery(query);
    var qLower = lower(q);
    var gen = ++generation;
    matches = [];
    current = -1;
    lastQuery = q;
    clearHighlight();
    if (!qLower) {
      emit(report, true);
      return snapshot(true);
    }
    var pdf = window.__kaviPdf || {};
    var doc = pdf.document;
    var total = pdf.pageCount || (doc && doc.numPages) || 0;
    if (!doc || !total) {
      emit(report, true);
      return snapshot(true);
    }
    for (var pageNum = 1; pageNum <= total; pageNum++) {
      if (gen !== generation) {
        return snapshot(true);
      }
      var page = await doc.getPage(pageNum);
      var content = await page.getTextContent();
      if (gen !== generation) {
        return snapshot(true);
      }
      var text = content.items.map(function(item) { return item.str || ''; }).join('');
      var hits = occurrences(lower(text), qLower);
      if (hits.length) {
        hits.forEach(function(charIndex) {
          matches.push({ page: pageNum, charIndex: charIndex });
        });
        if (current < 0) {
          current = 0;
        }
        emit(report, false);
      }
    }
    emit(report, true);
    return snapshot(true);
  }

  function move(delta) {
    if (!matches.length) {
      return snapshot(false);
    }
    current = (current + delta + matches.length) % matches.length;
    return snapshot(false);
  }

  function matchPage(index) {
    if (!matches.length) {
      return null;
    }
    var i = Math.max(0, Math.min(matches.length - 1, Math.floor(Number(index) || 0)));
    return matches[i].page;
  }

  function cancelPendingHighlight() {
    highlightGeneration += 1;
    if (pendingHighlight) {
      window.removeEventListener('kavi:pdf-page-ready', pendingHighlight);
      pendingHighlight = null;
    }
  }

  function markLayer(layer, qLower, expectedPage) {
    clearHighlight();
    var currentMarked = false;
    var currentMatch = current >= 0 ? matches[current] : null;
    layer.querySelectorAll('span').forEach(function(span) {
      if (lower(span.textContent).indexOf(qLower) < 0) {
        return;
      }
      span.classList.add('kavi-pdf-find-hit');
      if (!currentMarked && (!currentMatch || currentMatch.page === expectedPage)) {
        span.classList.add('kavi-pdf-find-current');
        currentMarked = true;
      }
    });
  }

  // Highlight the query on the expected page. When that page is not the live one
  // yet (a jump was just requested), the pending highlight subscribes to the
  // bridge's page-ready event and applies itself when the matching page (with its
  // text layer) is in the DOM. A newer highlight, clear() or a replaced document
  // cancels the pending one; there is no polling and no attempt limit.
  function highlight(query, page) {
    var q = normalizeQuery(query || lastQuery);
    var qLower = lower(q);
    var expectedPage = Math.max(1, Math.floor(Number(page) || currentPage() || 1));
    cancelPendingHighlight();
    var gen = highlightGeneration;
    var bridge = window.__kaviPdfBridge || {};
    var documentSeq = bridge.documentSeq;
    clearHighlight();
    if (!qLower) {
      return false;
    }
    function ready() {
      var live = window.__kaviPdfBridge || {};
      if (live.documentSeq !== documentSeq) {
        return null;
      }
      if (live.currentPage && Number(live.currentPage) !== expectedPage) {
        return false;
      }
      return textLayer() || false;
    }
    var layer = ready();
    if (layer === null) {
      return false;
    }
    if (layer) {
      markLayer(layer, qLower, expectedPage);
      return true;
    }
    pendingHighlight = function() {
      if (gen !== highlightGeneration) {
        return;
      }
      var next = ready();
      if (next === null) {
        cancelPendingHighlight();
        return;
      }
      if (!next) {
        return;
      }
      cancelPendingHighlight();
      markLayer(next, qLower, expectedPage);
    };
    window.addEventListener('kavi:pdf-page-ready', pendingHighlight);
    return false;
  }

  function clear() {
    generation += 1;
    cancelPendingHighlight();
    matches = [];
    current = -1;
    lastQuery = '';
    clearHighlight();
  }

  window.__kaviPdfFind = {
    search: search,
    count: function() { return matches.length; },
    currentIndex: currentIndex,
    next: function() { return move(1); },
    prev: function() { return move(-1); },
    matchPage: matchPage,
    highlight: highlight,
    clearHighlight: clearHighlight,
    clear: clear
  };
})();
";

/// Search progress or navigation update returned by the JavaScript find engine.
#[derive(Debug, Deserialize)]
pub struct Update {
    /// Total matches known so far.
    #[serde(default)]
    pub count: u32,
    /// Current match index, one-based; zero when no current match exists.
    #[serde(default)]
    pub current: u32,
    /// Page number of the current match.
    #[serde(default)]
    pub page: Option<u32>,
    /// Whether the current search stream is complete.
    #[serde(default)]
    pub done: bool,
}

/// Build the JavaScript request that runs a streaming search.
///
/// # Errors
///
/// Returns an error if the query cannot be serialized as JSON.
pub fn search_script(query: &str) -> Result<String, serde_json::Error> {
    let query_json = serde_json::to_string(query)?;
    Ok(format!(
        r"
(async function(){{
  try {{
    await window.__kaviPdfFind.search({query_json}, function(update) {{
      dioxus.send(JSON.stringify(update));
    }});
  }} catch (e) {{
    dioxus.send(JSON.stringify({{ count: 0, current: 0, page: null, done: true }}));
  }}
  dioxus.send('');
}})();
"
    ))
}

/// Build the JavaScript request that moves to the next match.
#[must_use]
pub const fn next_script() -> &'static str {
    "(function(){ var r = window.__kaviPdfFind && window.__kaviPdfFind.next ? window.__kaviPdfFind.next() : null; dioxus.send(JSON.stringify(r || { count: 0, current: 0, page: null, done: false })); dioxus.send(''); })();"
}

/// Build the JavaScript request that moves to the previous match.
#[must_use]
pub const fn prev_script() -> &'static str {
    "(function(){ var r = window.__kaviPdfFind && window.__kaviPdfFind.prev ? window.__kaviPdfFind.prev() : null; dioxus.send(JSON.stringify(r || { count: 0, current: 0, page: null, done: false })); dioxus.send(''); })();"
}

/// Build the JavaScript request that highlights matches on the rendered page.
///
/// # Errors
///
/// Returns an error if the query cannot be serialized as JSON.
pub fn highlight_script(query: &str, page: u32) -> Result<String, serde_json::Error> {
    let query_json = serde_json::to_string(query)?;
    Ok(format!(
        "window.__kaviPdfFind && window.__kaviPdfFind.highlight && window.__kaviPdfFind.highlight({query_json}, {page});"
    ))
}

/// Build the JavaScript request that clears find state and highlights.
#[must_use]
pub const fn clear_script() -> &'static str {
    "window.__kaviPdfFind && window.__kaviPdfFind.clear && window.__kaviPdfFind.clear();"
}

/// Parse a search update from JavaScript.
#[must_use]
pub fn parse_update(reply: &str) -> Option<Update> {
    serde_json::from_str(reply).ok()
}
