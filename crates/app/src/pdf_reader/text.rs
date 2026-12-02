//! JavaScript glue for native `PDF` text selection.

/// JavaScript selection helper for the fixed `PDF` text layer.
pub const TEXT_JS: &str = r"
(function(){
  if (window.__kaviPdfText && window.__kaviPdfText.anchorAt && window.__kaviPdfText.extendTo) {
    return;
  }

  var anchorNode = null;
  var anchorOffset = 0;
  var anchorActive = false;

  function pages() {
    var el = document.getElementById('kavi-pages');
    return el && el.getAttribute('data-kavi-content') === 'fixed' ? el : null;
  }

  function textLayer() {
    var root = pages();
    return root ? root.querySelector('.kavi-pdf-textLayer') : null;
  }

  function selection() {
    return window.getSelection ? window.getSelection() : null;
  }

  function rangeNode(range) {
    var node = range && range.commonAncestorContainer;
    return node && node.nodeType === 1 ? node : (node ? node.parentNode : null);
  }

  function insideTextLayer(node) {
    var layer = textLayer();
    var el = node && node.nodeType === 1 ? node : (node ? node.parentNode : null);
    return !!(layer && el && layer.contains(el));
  }

  function selectionInside(layer, sel) {
    if (!layer || !sel || sel.isCollapsed) {
      return false;
    }
    for (var i = 0; i < sel.rangeCount; i++) {
      var node = rangeNode(sel.getRangeAt(i));
      if (node && layer.contains(node)) {
        return true;
      }
    }
    return false;
  }

  function caretAt(x, y) {
    var range = null;
    var node = null;
    var offset = 0;
    if (document.caretRangeFromPoint) {
      range = document.caretRangeFromPoint(x, y);
      if (range) {
        node = range.startContainer;
        offset = range.startOffset;
      }
    } else if (document.caretPositionFromPoint) {
      var pos = document.caretPositionFromPoint(x, y);
      if (pos) {
        node = pos.offsetNode;
        offset = pos.offset;
        range = document.createRange();
        range.setStart(node, offset);
        range.collapse(true);
      }
    }
    if (!node || !insideTextLayer(node)) {
      return null;
    }
    return { node: node, offset: offset, range: range };
  }

  function rangeFromAnchorTo(node, offset) {
    var range = document.createRange();
    var probe = document.createRange();
    range.setStart(anchorNode, anchorOffset);
    range.collapse(true);
    probe.setStart(node, offset);
    probe.collapse(true);
    if (probe.compareBoundaryPoints(Range.START_TO_START, range) < 0) {
      range.setStart(node, offset);
      range.setEnd(anchorNode, anchorOffset);
    } else {
      range.setEnd(node, offset);
    }
    return range;
  }

  function enable() {
    var root = pages();
    if (!root) {
      return false;
    }
    root.classList.add('kavi-selecting');
    return true;
  }

  function disable() {
    var root = pages();
    if (root) {
      root.classList.remove('kavi-selecting');
    }
    anchorActive = false;
    return true;
  }

  function clear() {
    var sel = selection();
    if (sel) {
      sel.removeAllRanges();
    }
    anchorNode = null;
    anchorOffset = 0;
    anchorActive = false;
  }

  function anchorAt(x, y) {
    var caret = caretAt(x, y);
    var sel = selection();
    if (!caret || !sel) {
      return false;
    }
    var range = caret.range || document.createRange();
    range.setStart(caret.node, caret.offset);
    range.collapse(true);
    sel.removeAllRanges();
    sel.addRange(range);
    anchorNode = caret.node;
    anchorOffset = caret.offset;
    anchorActive = true;
    return true;
  }

  function extendTo(x, y) {
    var caret = caretAt(x, y);
    var sel = selection();
    if (!anchorActive || !anchorNode || !caret || !sel) {
      return false;
    }
    if (sel.extend) {
      try {
        sel.extend(caret.node, caret.offset);
        return true;
      } catch (_) {}
    }
    try {
      var range = rangeFromAnchorTo(caret.node, caret.offset);
      sel.removeAllRanges();
      sel.addRange(range);
      return true;
    } catch (_) {
      return false;
    }
  }

  document.addEventListener('copy', function(e) {
    var layer = textLayer();
    var sel = selection();
    if (!selectionInside(layer, sel)) {
      return;
    }
    var text = sel.toString();
    if (!text || !e.clipboardData) {
      return;
    }
    e.clipboardData.setData('text/plain', text);
    e.preventDefault();
  }, true);

  window.__kaviPdfText = {
    enable: enable,
    disable: disable,
    clear: clear,
    anchorAt: anchorAt,
    extendTo: extendTo
  };
})();
";
