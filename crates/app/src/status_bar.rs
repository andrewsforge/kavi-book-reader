//! Clock and battery indicator in the reader header.
//!
//! Updated by native JS via `id` (survives header remounting on
//! mode changes): the clock every half-minute, the battery via the Battery Status API
//! (Chromium/Android). Where the API is absent (desktop `webkit2gtk`) the battery
//! indicator is hidden, leaving only the clock.

use dioxus::prelude::*;

/// JS updater: attached once, writes into elements by `id`.
pub const STATUS_JS: &str = r"
(function(){
  if (window.__kaviStatus) return;
  window.__kaviStatus = true;
  function tick(){
    var d = new Date();
    var t = String(d.getHours()).padStart(2,'0') + ':' + String(d.getMinutes()).padStart(2,'0');
    var c = document.getElementById('kavi-clock');
    if (c) c.textContent = t;
  }
  tick();
  setInterval(tick, 30000);
  function hideBatt(){
    var w = document.getElementById('kavi-batt-wrap');
    if (w) w.style.display = 'none';
  }
  if (navigator.getBattery) {
    navigator.getBattery().then(function(b){
      function upd(){
        var p = Math.round(b.level * 100);
        var f = document.getElementById('kavi-batt-fill');
        var t = document.getElementById('kavi-batt-pct');
        if (f) f.style.width = Math.max(2, Math.round(20 * b.level)) + 'px';
        if (t) t.textContent = p + '%';
      }
      upd();
      b.addEventListener('levelchange', upd);
      setInterval(upd, 60000);
    }, hideBatt);
  } else {
    hideBatt();
  }
})();
";

/// Status spans for the right corner of the header: clock, battery icon, percentage.
pub fn status() -> Element {
    rsx! {
        span { class: "rh-status",
            span { id: "kavi-clock" }
            span { id: "kavi-batt-wrap", class: "rh-batt-wrap",
                span { class: "rh-batt", span { id: "kavi-batt-fill" } }
                span { id: "kavi-batt-pct" }
            }
        }
    }
}
