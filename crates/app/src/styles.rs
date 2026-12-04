//! Styles of the Dioxus app and the table-of-contents panel.

#[cfg(target_os = "android")]
pub mod app_update;
mod book_search;
mod library;
mod reader;
mod settings;
mod welcome;

/// Shared semantic geometry, prepared once rather than on reader updates.
pub static READER_CSS: std::sync::LazyLock<String> =
    std::sync::LazyLock::new(ebook_engine::style::reader::browser_css);

/// Adaptive theme: column width, margins and font size adapt to the screen.
pub const CSS: &str = concat!(
    r#"
* { box-sizing: border-box; }
:root {
    /* Themes are controlled by the app (ui_dark/content_dark): we declare scheme
       support so that Android WebView (release, dark system) does not turn on its
       own algorithmic darkening on top of our layout. */
    color-scheme: light dark;
    --user-bg: #fdfdfb;
    --user-bg-dark: #16181c;
    /* Book content (background/text/dividers) — light theme by default. */
    --content-bg: var(--user-bg); --content-fg: #1c1c1c; --content-line: #d8d4cc; --content-muted: #6b6b6b;
    /* Interface (panels, library, table of contents) — light theme by default. */
    --ui-bg: #fdfdfb; --ui-fg: #1c1c1c; --ui-line: #d8d4cc; --ui-muted: #6b6b6b; --ui-panel: rgba(253, 253, 251, .98); --ui-shade: rgba(0, 0, 0, .28);
    /* Overlays (Liquid-glass) and settings cards — light theme. */
    --sheet-bg: rgba(250, 250, 252, .82); --sheet-border: rgba(0, 0, 0, .07);
    --card-bg: rgba(255, 255, 255, .66); --card-border: rgba(0, 0, 0, .07); --row-divider: rgba(0, 0, 0, .06);
    --seg-track: rgba(118, 118, 128, .14); --seg-thumb: #ffffff; --slider-track: rgba(118, 118, 128, .24);
    --m-left: 28px; --m-right: 28px; --m-top: 28px; --m-bottom: 28px; --gutter: 48px;
    --ui-font: "Helvetica Neue", Arial, Roboto, "Noto Sans", -apple-system, "Segoe UI", sans-serif;
    --font-body: Georgia, "PT Serif", "Times New Roman", serif;
    --font-heading: var(--font-body); --font-note: var(--font-body); --font-verse: var(--font-body);
    --scale-heading: 140; --scale-note: 82; --scale-verse: 100;
    --header-color: #6b6b6b; --note-color: #6b6b6b;
}
/* The content theme and the interface theme are independent (classes .content-dark / .ui-dark). */
.reader { --content-bg: var(--user-bg); }
.reader.content-dark { --content-bg: var(--user-bg-dark); --content-fg: #e6e6e6; --content-line: #333; --content-muted: #9aa0a6; }
/* Dark UI — graphite (not full black). */
.reader.ui-dark { --ui-bg: #2b2d31; --ui-fg: #e8e8ea; --ui-line: #3f4248; --ui-muted: #a0a4ab; --ui-panel: rgba(43, 45, 49, .98); --ui-shade: rgba(0, 0, 0, .45);
    --sheet-bg: rgba(43, 45, 49, .80); --sheet-border: rgba(255, 255, 255, .09);
    --card-bg: rgba(66, 69, 75, .5); --card-border: rgba(255, 255, 255, .09); --row-divider: rgba(255, 255, 255, .075);
    --seg-track: rgba(128, 130, 138, .28); --seg-thumb: #63666d; --slider-track: rgba(128, 130, 138, .36); }

html, body { margin: 0; height: 100%; }
.reader {
    position: relative; isolation: isolate;
    min-height: 100vh; background: var(--content-bg); color: var(--content-fg);
    /* The whole interface — sans-serif; the book text (.page) overrides to --font-body. */
    font-family: var(--ui-font);
}
.reader.paged {
    display: flex; flex-direction: column;
    min-height: 0; height: 100vh; height: 100dvh;
}
/* The background is a separate fixed layer behind the content (instead of
   background-attachment: fixed, which in webkit leaves "imprints"
   on overlay repaint). Scroll/single column — one image. */
.reader::before {
    content: ""; position: fixed; inset: 0; z-index: -1; pointer-events: none;
    background-image: var(--bg-img, none); background-size: cover; background-position: center;
}
/* 2-page mode: two backgrounds side by side — each on its own half of the window. */
.reader.paged.cols2::before {
    background-image: var(--bg-img, none), var(--bg-img-mirror, var(--bg-img, none));
    background-size: 50% 100%, 50% 100%;
    background-position: left center, right center;
    background-repeat: no-repeat;
}
/* Central control-invocation zone (tap/click in the middle of the window). A
   narrow 20vw band: the wide outer page-turn bands (gesture.rs) must win, the
   center only invokes the menu. */
.tap-center { position: fixed; top: 0; bottom: 0; left: 40vw; right: 40vw; z-index: 5; }
/* The zone is transparent to the pointer in content modes. In paged mode the
   paginator's document delegate (gesture.rs) owns gestures; in scroll mode the
   center-tap delegate (main.rs) routes clicks here programmatically. */
.reader .tap-center { pointer-events: none; }
/* ── Overlays: bottom sheet (mobile) / center modal (desktop), Liquid-glass ── */
.menu-shade { position: fixed; inset: 0; z-index: 40; background: var(--ui-shade);
    -webkit-backdrop-filter: blur(3px); backdrop-filter: blur(3px); }
.menu-sheet, .settings-sheet {
    position: fixed; left: 0; right: 0; bottom: 0; z-index: 41;
    background: var(--sheet-bg); color: var(--ui-fg);
    -webkit-backdrop-filter: saturate(180%) blur(24px); backdrop-filter: saturate(180%) blur(24px);
    border-top: 1px solid var(--sheet-border); border-radius: 22px 22px 0 0;
    box-shadow: 0 -1.2rem 3rem rgba(0, 0, 0, .26);
    padding: .4rem 0 1.1rem;
    animation: kavi-sheet-up .3s cubic-bezier(.22, .61, .36, 1);
}
@keyframes kavi-sheet-up { from { transform: translateY(100%); } to { transform: translateY(0); } }
.settings-sheet { max-height: 88vh; display: flex; flex-direction: column; overflow: hidden; padding-top: 0; }
/* Scrolling — on the inner layer, NOT on the glass container: otherwise WebKit
   repaints and re-blurs the whole sheet every frame (scroll stutter). */
/* Desktop: gesture pan is driven by JS (mouse; touch-action does not affect the mouse).
   Android/iOS: JS is not attached at all — native touch scroll with the platform's inertia (pan-y). */
.sheet-scroll { flex: 1 1 auto; min-height: 0; overflow-y: auto; overscroll-behavior: contain; touch-action: pan-y; }
/* Grabber handle at the top of the sheet (the mobile "pull/dismiss" pattern). */
.sheet-grabber { width: 38px; height: 5px; border-radius: 3px; background: var(--ui-muted);
    opacity: .45; margin: .2rem auto .4rem; }
.overlay-grip { flex: 0 0 44px; min-height: 44px; display: grid; place-items: center;
    touch-action: none; user-select: none; -webkit-user-select: none; cursor: grab; }
.overlay-grip .sheet-grabber { margin: 0; pointer-events: none; }
.overlay-grip[data-dragging=true] { cursor: grabbing; }

.menu-title { font-size: .92rem; color: var(--ui-muted); text-align: center; margin: 0 1rem .7rem;
    white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
.menu-row { display: flex; flex-wrap: wrap; gap: .5rem; align-items: center; justify-content: center; padding: 0 1rem; }
/* Quick-panel buttons — fully round, with an icon/symbol centered
   (no labels). Equal width and height + border-radius:50% make a circle. */
.menu-sheet .menu-row button { font: inherit; font-size: 1.5rem; width: 3.4rem; height: 3.4rem;
    padding: 0; line-height: 1; display: inline-flex; align-items: center; justify-content: center;
    background: var(--seg-track); color: var(--ui-fg); border: 0; border-radius: 50%; cursor: pointer;
    transition: background .15s, transform .1s; }
.menu-sheet .menu-row button:hover { background: var(--card-border); }
.menu-sheet .menu-row button:active { transform: scale(.96); }
.menu-ico-svg { width: 1.7rem; height: 1.7rem; display: block; }
.menu-sheet .menu-row .menu-rotate-svg { width: 100%; height: 100%; }

"#,
    settings::css!(),
    welcome::css!(),
    r#"/* ── Table of contents: a glass center modal in the style of the settings panel,
      a 10% margin from all window edges. ── */
.toc-sheet {
    position: fixed; inset: 10%; z-index: 41;
    background: var(--sheet-bg); color: var(--ui-fg);
    -webkit-backdrop-filter: saturate(180%) blur(24px); backdrop-filter: saturate(180%) blur(24px);
    border: 1px solid var(--sheet-border); border-radius: 22px;
    box-shadow: 0 1.2rem 3rem rgba(0, 0, 0, .3);
    padding: .6rem 0 .9rem;
    display: flex; flex-direction: column; overflow: hidden;
    animation: kavi-toc-pop .24s cubic-bezier(.22, .61, .36, 1);
}
@keyframes kavi-toc-pop { from { opacity: 0; transform: scale(.97); } to { opacity: 1; transform: scale(1); } }
.toc-card { margin-bottom: .9rem; }
.toc-empty { padding: 1.4rem; color: var(--ui-muted); font-size: 1.1rem; }
/* Items — large touch targets (mobile-first), inset-card rows like .set-row. */
.toc-item {
    width: 100%; display: grid; grid-template-columns: auto minmax(0, 1fr) auto; gap: .65rem;
    align-items: center; padding: .85rem 1.3rem; min-height: 54px; border: 0; background: transparent;
    color: var(--ui-fg); text-align: left; cursor: pointer; font: inherit; font-size: 1.12rem;
}
/* Branch-expand chevron: a 90° rotation on expand, a soft spring. */
.toc-chev { display: inline-flex; align-items: center; justify-content: center;
    width: 1.1rem; color: var(--ui-muted);
    transition: transform .22s cubic-bezier(.22, .61, .36, 1); }
.toc-chev.open { transform: rotate(90deg); color: var(--ui-fg); }
/* The page number on a parent item — a separate navigation touch target. */
.toc-page { padding: .2rem 0 .2rem .8rem; }
.toc-item + .toc-item { border-top: 1px solid var(--row-divider); }
.toc-item:hover { background: rgba(128, 128, 128, .10); }
.toc-item:active { background: rgba(128, 128, 128, .16); }
.toc-title { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.toc-page { color: var(--ui-muted); font-variant-numeric: tabular-nums; font-size: 1.02rem; }

"#,
    reader::css!(),
    book_search::css!(),
    r#"/* Phone: a slightly more compact panel. */
@media (max-width: 600px) {
    .menu-row { gap: .4rem; }
    /* Narrow screen (phone portrait): the library actions row is an EVEN 3×2 grid so the
       buttons don't "dance" in ragged rows. The heading is hidden (the "Library" path
       is there in the row below anyway); buttons are of equal width (1fr), filling the cell.
       The .library prefix raises specificity above the base .lib-bar-actions (display:flex),
       which is declared lower in the file and would otherwise override the grid. */
    .library .lib-bar { padding: .55rem; }
    .library .lib-bar-actions { display: grid; grid-template-columns: repeat(3, 1fr); gap: .4rem; }
    .library .lib-bar-actions strong { display: none; }
    .library .lib-bar-actions button { width: 100%; box-sizing: border-box; padding: .5rem .4rem;
        font-size: .86rem; border-radius: .55rem; text-align: center; }
}
/* Wide desktop: a slightly wider column. */
@media (min-width: 1200px) { .page { max-width: 46rem; } }

"#,
    library::css!(),
    r#"/* Library scan spinner — a modern arc circle. */
.lib-loading { flex: 1; display: flex; flex-direction: column; align-items: center; justify-content: center;
    gap: 1.1rem; color: var(--ui-muted); }
.lib-loading .spinner-text { font-size: .92rem; letter-spacing: .02em; }
.spinner { width: 52px; height: 52px; border-radius: 50%;
    background: conic-gradient(from 0deg, rgba(128, 128, 128, .12), var(--ui-fg));
    -webkit-mask: radial-gradient(farthest-side, transparent calc(100% - 6px), #000 0);
            mask: radial-gradient(farthest-side, transparent calc(100% - 6px), #000 0);
    animation: kavi-spin .85s linear infinite; }
/* A small spinner in the bar during a background rebuild. */
.spinner-sm { width: 18px; height: 18px; border-radius: 50%;
    background: conic-gradient(from 0deg, transparent, var(--ui-muted));
    -webkit-mask: radial-gradient(farthest-side, transparent calc(100% - 3px), #000 0);
            mask: radial-gradient(farthest-side, transparent calc(100% - 3px), #000 0);
    animation: kavi-spin .8s linear infinite; }
@keyframes kavi-spin { to { transform: rotate(1turn); } }
/* The page owner controls status only; the retained welcome supplies the media. */
#kavi-warm { position: absolute; inset: 0; z-index: 4; display: none;
    align-items: center; justify-content: center; }
#kavi-warm[data-visible=true] { display: flex; }
.kavi-warm-spin { width: 72px; height: 72px; border-radius: 50%;
    background: conic-gradient(from 0deg,rgba(224,189,110,.08),#e0bd6e);
    -webkit-mask: radial-gradient(farthest-side,transparent calc(100% - 7px),#000 0);
    mask: radial-gradient(farthest-side,transparent calc(100% - 7px),#000 0);
    animation: kavi-spin .9s linear infinite; }
#kavi-warm > div:not(.kavi-warm-spin) { background: rgba(0,0,0,.7); color: #fff !important; border-radius: 14px; }
/* Android all-files-access gate — the only screen shown until access is granted. */
.access-gate { position: fixed; inset: 0; z-index: 200; display: flex; align-items: center;
    justify-content: center; padding: 7vw; background: #1c1814; }
.access-gate-card { max-width: 34rem; display: flex; flex-direction: column; gap: 1.3rem;
    align-items: center; text-align: center; }
.access-gate-title { font-size: 1.5rem; font-weight: 700; color: #f4dca0;
    text-shadow: 0 1px 4px rgba(0, 0, 0, .85); }
.access-gate-body { font-size: 1.05rem; line-height: 1.5; color: #d8c8a8; }
.access-gate-btn { margin-top: .4rem; padding: .7rem 2rem; border: none; border-radius: 8px;
    background: #e0bd6e; color: #1c1814; font-size: 1.05rem; font-weight: 700; cursor: pointer; }
.access-gate-btn:hover { background: #f0d090; }
/* Text fields: we allow selection — it's needed by the "Select all" item of our
   menu (highlights the text). The NATIVE system selection toolbar, which would otherwise
   duplicate our floating menu, is suppressed in Kotlin (startActionMode→null in
   RustWebView), not here. Only text types — range/color/checkbox are left alone. */
input:not([type]), input[type=text], input[type=password], input[type=search], textarea {
    -webkit-user-select: text; user-select: text;
    -webkit-touch-callout: none;
    cursor: text;
}
/* Password field with an eye: the eye is absolutely positioned on the right inside the field,
   with a right padding on the input so the text doesn't slip under the icon. */
.pass-wrap { position: relative; display: inline-flex; align-items: center; }
.pass-input { padding-right: 2.4rem; }
.pass-eye { position: absolute; right: .25rem; top: 50%; transform: translateY(-50%);
    background: none; border: 0; padding: .2rem .35rem; cursor: pointer; font-size: 1.05rem;
    line-height: 1; opacity: .65; }
.pass-eye:hover { opacity: 1; }
.pass-eye-ico { display: block; }
/* Field with a floating menu: a relative container so the menu (and the password eye)
   are positioned relative to it. inline-flex — the input and the eye in a row. */
.clip-field { position: relative; display: inline-flex; align-items: center; }
/* Imitation of the system Android floating selection toolbar (the native one is suppressed
   with startActionMode=null — otherwise it duplicated). A pill plate strictly ABOVE the field,
   centered (no JS coordinates — hence no position "jump"). Colors follow the app's UI
   theme: light by default, dark under .ui-dark, no hardcoding. */
.clip-menu { position: absolute; left: 50%; bottom: calc(100% + 12px);
    transform: translateX(-38%); z-index: 401;
    display: flex; overflow: hidden; border-radius: 11px;
    background: #f3f3f4; color: #1b1b1b;
    box-shadow: 0 3px 14px rgba(0, 0, 0, .28);
    animation: kavi-clip-pop .14s cubic-bezier(.22, .61, .36, 1); }
.ui-dark .clip-menu { background: #2f2f31; color: #f0f0f0;
    box-shadow: 0 3px 16px rgba(0, 0, 0, .55); }
@keyframes kavi-clip-pop {
    from { opacity: 0; transform: translateX(-38%) translateY(6px); }
    to { opacity: 1; transform: translateX(-38%) translateY(0); } }
.clip-item { background: none; border: 0; white-space: nowrap; cursor: pointer;
    color: inherit; padding: .72rem 1.05rem; font-size: .92rem; line-height: 1; }
.clip-item:active { background: rgba(0, 0, 0, .10); }
.ui-dark .clip-item:active { background: rgba(255, 255, 255, .14); }
.clip-item + .clip-item { border-left: 1px solid rgba(128, 128, 128, .28); }
/* Dimming brightness overlay ("below the hardware minimum"): a black layer over
   everything, opacity is set inline from the control. pointer-events:none — gestures,
   taps and page-turns pass through to the reader content. */
.bright-overlay { position: fixed; inset: 0; background: #000; pointer-events: none;
    z-index: 300; opacity: 0; transition: opacity .08s linear; }
/* Brightness level indicator (a short vertical bar near the left edge during a
   swipe): a track + a fill, fades out after the gesture. */
.bright-hud { position: fixed; left: .7cm; top: 50%; transform: translateY(-50%);
    width: 6px; height: 38vh; border-radius: 3px; z-index: 320; pointer-events: none;
    background: rgba(255, 255, 255, .18); opacity: 0; transition: opacity .2s; }
.bright-hud.on { opacity: 1; }
.bright-hud-fill { position: absolute; left: 0; right: 0; bottom: 0; border-radius: 3px;
    background: #e0bd6e; }
"#
);
