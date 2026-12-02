//! One-shot first-run/reset mode selection from the mounted `WebView` viewport.

use super::Settings;
use dioxus::prelude::*;

/// Deserializing an existing settings record always preserves its chosen mode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Initialization {
    /// No saved mode: wait for one mounted viewport measurement.
    Pending,
    /// A stored or explicitly resolved choice; no geometry observer remains.
    #[default]
    Ready,
    /// Non-persisted reading fallback after an unreadable settings record.
    ReadOnly,
}

impl Settings {
    /// Whether reading may start; failed storage uses a non-persisted fallback.
    #[must_use]
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(crate) fn reading_mode_ready(&self) -> bool {
        self.reading_mode != Initialization::Pending
    }

    /// Honor an explicit page/scroll choice, including during first-run setup.
    #[allow(
        clippy::missing_const_for_fn,
        reason = "Logical instrumentation is non-const in debug tracing builds"
    )]
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(crate) fn choose_paged(&mut self, paged: bool) {
        self.paged = paged;
    }

    /// Honor an explicit column choice without changing the page/scroll mode.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(crate) fn choose_columns(&mut self, two: bool) {
        self.two_col = two;
        self.accept_explicit_mode();
    }

    fn accept_explicit_mode(&mut self) {
        if self.reading_mode == Initialization::Pending {
            self.reading_mode = Initialization::Ready;
        }
    }
}

const STOP: &str = "window.__kaviReadingModeStop&&window.__kaviReadingModeStop();";
const PROBE: &str = r"
if(window.__kaviReadingModeStop)window.__kaviReadingModeStop();
var done=false, mount=null, size=null;
function stop(){
  if(done)return;done=true;
  if(mount)mount.disconnect();if(size)size.disconnect();
  window.removeEventListener('resize',measure);
  document.removeEventListener('visibilitychange',measure);
  if(window.__kaviReadingModeStop===stop)delete window.__kaviReadingModeStop;
}
function measure(){
  if(done||document.visibilityState!=='visible'||!document.querySelector('.reader'))return;
  var width=document.documentElement.clientWidth,height=window.innerHeight;
  if(!(width>0&&height>0))return;
  stop();dioxus.send({width:width,height:height});
}
window.__kaviReadingModeStop=stop;
mount=new MutationObserver(measure);mount.observe(document.documentElement,{childList:true,subtree:true});
if(window.ResizeObserver){size=new ResizeObserver(measure);size.observe(document.documentElement);}
window.addEventListener('resize',measure);
document.addEventListener('visibilitychange',measure);measure();
";

#[derive(serde::Deserialize)]
struct Geometry {
    width: f64,
    height: f64,
}

/// Install in App before reflow hooks; only the pending-state transition restarts it.
/// The resource owns its local task; disposal stops the browser's retained observers.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn install(mut cfg: Signal<Settings>) {
    let pending = use_memo(move || {
        let settings = cfg.read();
        (settings.reading_mode == Initialization::Pending)
            .then_some(settings.reading_mode_generation)
    });
    use_resource(move || async move {
        let Some(generation) = pending() else {
            document::eval(STOP);
            return;
        };
        let mut eval = document::eval(PROBE);
        let geometry = match eval.recv::<Geometry>().await {
            Ok(geometry) => geometry,
            Err(error) => {
                #[cfg(all(debug_assertions, feature = "trace_logs"))]
                tracing::warn!(?error, "Reading-mode geometry unavailable");
                #[cfg(not(all(debug_assertions, feature = "trace_logs")))]
                drop(error);
                return;
            }
        };
        if !geometry.width.is_finite()
            || !geometry.height.is_finite()
            || geometry.width <= 0.0
            || geometry.height <= 0.0
            || cfg.peek().reading_mode != Initialization::Pending
            || cfg.peek().reading_mode_generation != generation
        {
            return;
        }
        let two_col = geometry.width > geometry.height;
        cfg.with_mut(|settings| {
            settings.two_col = two_col;
            settings.reading_mode = Initialization::Ready;
        });
        #[cfg(feature = "perf_metrics")]
        crate::perf_metrics::record(crate::perf_metrics::Event::ReadingMode {
            width: geometry.width,
            height: geometry.height,
            paged: cfg.peek().paged,
            two_col,
        });
    });
    use_drop(move || {
        document::eval(STOP);
    });
}

/// Restart first-run selection after an explicit reset without unblocking failed storage.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn reset(mut cfg: Signal<Settings>) {
    let current = cfg.peek();
    let blocked = current.save_blocked;
    let generation = current.reading_mode_generation.wrapping_add(1);
    drop(current);
    cfg.set(Settings {
        reading_mode_generation: generation,
        save_blocked: blocked,
        ..Settings::default()
    });
}
