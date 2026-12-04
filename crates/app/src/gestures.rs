//! Center-menu activation and desktop gesture-based scrolling.
//!
//! A single delegated document handler covers ALL scrollable
//! UI containers (settings, library shelves and folders, the letter index,
//! the table of contents, the book scroll) — including ones created later: targets are found
//! via `closest()` at gesture time, no `MutationObserver` needed.
//!
//! Behavior: wheel — raw `scrollTop` 1:1 (without `WebKitGTK` glide-easing
//! on inner scrollers); gesture — a vertical mouse drag-pan without inertia,
//! 8px threshold with a vertical dominance; on `input/select/textarea` the gesture does not
//! start (their drag is their own function), on buttons and cards it does start
//! (the mobile convention), and an accidental `click` after a pan is suppressed.
//!
//! Scrolling is desktop-only; Android/iOS retain native touch scrolling.
//! Center-menu activation is shared by all platforms.

/// Desktop scroll delegate, attached once at app startup.
#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub const GESTURES_JS: &str = r"
(function(){
  if (window.__kaviPanGlobal) return;
  window.__kaviPanGlobal = true;

  var SCROLLABLE = '.sheet-scroll, .lib-shelves, .lib-authors, .lib-folders, .lib-letters, .lib-browse, .picker-list, .color-grid';

  // The first ACTUALLY overflowing scroller up the chain: a nested
  // .lib-shelves inside .lib-folders ('Folders' mode) is not itself overflowing —
  // the parent must be scrolled, otherwise the wheel/gesture died (P-011).
  function overflowedFrom(t){
    if (!t || !t.closest) return null;
    var el = t.closest(SCROLLABLE);
    while (el && el.scrollHeight <= el.clientHeight + 1) {
      el = el.parentElement ? el.parentElement.closest(SCROLLABLE) : null;
    }
    return el;
  }
  function scrollTarget(t){
    var el = overflowedFrom(t);
    if (el) return el;
    // The book scroll scrolls the document itself.
    if (t && t.closest && t.closest('.reader.scroll')) return document.scrollingElement;
    return null;
  }

  document.addEventListener('wheel', function(e){
    if(window.__kaviActiveModal?.blocked || (window.__kaviImagePreview && window.__kaviImagePreview.isOpen())) return;
    var el = overflowedFrom(e.target);
    if (!el) return; // no overflowing scroller — native behavior
    var k = e.deltaMode === 1 ? 40 : (e.deltaMode === 2 ? el.clientHeight : 1);
    el.scrollTop += e.deltaY * k;
    e.preventDefault();
  }, { passive: false });

  var id = null, el = null, capture = null, x0 = 0, y0 = 0, last = 0, pan = false, panned = false;
  window.addEventListener('kavi:modal-state', function(){
    var previous=id, target=capture;
    id=null;el=null;capture=null;pan=false;panned=false;
    try{if(target&&target.hasPointerCapture(previous))target.releasePointerCapture(previous);}catch(_){}
  });
  function noPan(t){ return t.closest && t.closest('input, select, textarea, .book-search-ui, .overlay-grip'); }

  document.addEventListener('pointerdown', function(e){
    if(window.__kaviActiveModal?.blocked || (window.__kaviImagePreview && window.__kaviImagePreview.isOpen())) return;
    panned = false; // suppress only a click born FROM the previous gesture
    if (e.pointerType === 'mouse' && e.button !== 0) return;
    if (noPan(e.target)) return;
    var s = scrollTarget(e.target);
    if (!s) return;
    id = e.pointerId; el = s; x0 = e.clientX; y0 = last = e.clientY; pan = false;
  }, true);

  document.addEventListener('pointermove', function(e){
    if(window.__kaviActiveModal?.blocked || (window.__kaviImagePreview && window.__kaviImagePreview.isOpen())) return;
    if (e.pointerId !== id || !el) return;
    var dx = e.clientX - x0, dy = e.clientY - y0;
    if (!pan){
      if (Math.abs(dy) < 8 || Math.abs(dy) <= Math.abs(dx)) return;
      pan = true;
      try { e.target.setPointerCapture(id); capture=e.target; } catch(_){}
    }
    el.scrollTop -= e.clientY - last;
    last = e.clientY;
    e.preventDefault();
  }, true);

  function end(e){
    if (e.pointerId !== id) return;
    if (pan) panned = true;
    var previous=id,target=capture;
    id = null; el = null; capture = null; pan = false;
    try{if(target&&target.hasPointerCapture(previous))target.releasePointerCapture(previous);}catch(_){}
  }
  document.addEventListener('pointerup', end, true);
  document.addEventListener('pointercancel', end, true);

  document.addEventListener('click', function(e){
    if(window.__kaviActiveModal?.blocked){panned=false;return;}
    if (panned){ panned = false; e.stopPropagation(); e.preventDefault(); }
  }, true);
})();
";

/// Cross-platform center-menu delegate, including short taps on illustrations.
pub const CENTER_TAP_JS: &str = r"
(function(){
  if (window.__kaviCenterTap) return;
  window.__kaviCenterTap = true;
  document.addEventListener('click', function(e){
    if (e.defaultPrevented || window.__kaviActiveModal?.blocked) return;
    var target = e.target;
    if (!target || !target.closest || target.closest('.tap-center')) return;
    if (target.closest('button, input, select, textarea, a, [role=button]')) return;
    if (document.querySelector('.reader.welcome-screen, .menu-shade, .settings-sheet, .library, .picker-shade')) return;
    var preview = window.__kaviImagePreview;
    if (preview && preview.isOpen()) return;
    if (document.querySelector('.reader.paged #kavi-pages')) return;
    if (e.clientX > innerWidth * 0.4 && e.clientX < innerWidth * 0.6){
      var center = document.querySelector('.tap-center');
      if (center) center.click();
    }
  }, true);
})();
";
