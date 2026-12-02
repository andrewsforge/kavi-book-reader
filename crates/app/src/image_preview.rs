//! Fullscreen previews of reflow body images without changing reader layout.

mod activation;
mod backdrop;
mod gestures;
mod overlay;
mod transform;

use activation::observation;
use dioxus::prelude::*;
use overlay::trace;

const CSS: &str = r"
.image-preview {
    position: fixed; z-index: 250; display: flex; flex-direction: column;
    box-sizing: border-box; overflow: hidden; background: #fdfdfb; color: #1c1c1c;
    padding: env(safe-area-inset-top) env(safe-area-inset-right) env(safe-area-inset-bottom) env(safe-area-inset-left);
    touch-action: none; overscroll-behavior: contain; user-select: none; -webkit-user-select: none;
}
/* Keep controls outside the reader's left-edge brightness strip. */
.image-preview-toolbar { display: flex; align-items: flex-start; justify-content: space-between; gap: .5rem;
    flex: 0 0 auto; position: relative; z-index: 1; padding: .25rem .5rem .25rem calc(1cm + .25rem); }
.image-preview-backdrops { display: flex; align-items: center; flex-wrap: wrap; gap: .2rem; min-width: 0;
    padding: .2rem; border-radius: 12px; background: var(--preview-panel, #eee); color: var(--preview-fg, #1c1c1c); }
.image-preview-backdrops button { font: 500 .9rem/1.2 sans-serif; padding: .4rem .65rem; min-height: 40px;
    border: 0; border-radius: 9px; background: transparent; color: inherit; cursor: pointer; }
.image-preview-backdrops button[aria-pressed=true] { background: var(--preview-fg, #1c1c1c); color: var(--preview-bg, #fff); }
.image-preview-backdrops button:disabled { opacity: .5; cursor: default; }
.image-preview-backdrops button:focus-visible { outline: 2px solid currentColor; outline-offset: -3px; }
.image-preview-close { min-width: 44px; min-height: 44px; flex: 0 0 auto; padding: .3rem .7rem; border: 0; border-radius: 12px;
    background: var(--preview-panel, #eee); color: var(--preview-fg, #1c1c1c); font: 1.5rem/1 sans-serif; cursor: pointer; }
.image-preview-close:focus-visible { outline: 2px solid currentColor; outline-offset: -4px; }
.image-preview-stage { flex: 1 1 auto; min-height: 0; min-width: 0; display: flex; align-items: center; justify-content: center; }
.image-preview-picture { position: fixed; display: block; margin: 0; border: 0; padding: 0;
    max-width: none; max-height: none; object-fit: contain; transform-origin: top left;
    pointer-events: none; user-select: none; -webkit-user-select: none; }
.image-preview-error { margin: 1rem; font: 1rem/1.5 sans-serif; text-align: center; }
";

const SCRIPT: &str = concat!(
    "if(window.__kaviImagePreview) return;\n",
    trace!(channel),
    activation::script!(),
    overlay::script!(),
    backdrop::script!(),
    transform::script!(),
    gestures::script!(),
);

/// Install previews of book illustrations once per app mount.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn use_image_preview(cfg: Signal<crate::settings::Settings>) {
    use_drop(|| {
        document::eval("if(window.__kaviImagePreview)window.__kaviImagePreview.dispose();");
    });
    let language = use_memo(move || cfg.read().language.clone());
    use_effect(|| {
        let labels = serde_json::json!({
            "title": crate::i18n::tr("image.preview"),
            "close": crate::i18n::tr("image.close"),
            "error": crate::i18n::tr("image.error"),
            "backdrop": crate::i18n::tr("image.backdrop"),
            "auto": crate::i18n::tr("image.backdrop_auto"),
            "book": crate::i18n::tr("image.backdrop_book"),
            "light": crate::i18n::tr("image.backdrop_light"),
            "dark": crate::i18n::tr("image.backdrop_dark"),
            "css": CSS,
        });
        let eval = document::eval(&format!("(function(labels){{{SCRIPT}}})({labels});"));
        #[cfg(all(debug_assertions, feature = "trace_logs"))]
        spawn(async move {
            let mut eval = eval;
            while let Ok(message) = eval.recv::<String>().await {
                tracing::trace!(%message, "Image preview");
            }
        });
        #[cfg(not(all(debug_assertions, feature = "trace_logs")))]
        let _ = eval;
    });
    use_effect(move || {
        let _ = language();
        let labels = serde_json::json!({
            "title": crate::i18n::tr("image.preview"),
            "close": crate::i18n::tr("image.close"),
            "error": crate::i18n::tr("image.error"),
            "backdrop": crate::i18n::tr("image.backdrop"),
            "auto": crate::i18n::tr("image.backdrop_auto"),
            "book": crate::i18n::tr("image.backdrop_book"),
            "light": crate::i18n::tr("image.backdrop_light"),
            "dark": crate::i18n::tr("image.backdrop_dark"),
        });
        document::eval(&format!(
            "if(window.__kaviImagePreview) window.__kaviImagePreview.updateLabels({labels});"
        ));
    });
}
