//! Settings stylesheet declarations.

macro_rules! css {
    () => {
        r#"/* ── Settings header: outside the scroll layer, on the sheet glass — no sticky and no second blur ── */
.set-head { display: flex; align-items: center; gap: .6rem; padding: .2rem 1.1rem .7rem; }
.backdrop-controls { border: 0; padding: 0; margin: 0; min-width: 0; }
.bg-pick { position: absolute; inset: 0; width: 100%; height: 100%; border: 0; padding: 0; background: transparent; cursor: pointer; }
.backdrop-help { padding: .4rem 1rem .8rem; color: var(--ui-muted); font-size: .9rem; }
.set-title { flex: 1; font-size: 1.34rem; font-weight: 700; letter-spacing: -.01em; }
.set-reset { font: inherit; font-size: 1rem; background: transparent; border: 0; color: var(--ui-muted); padding: .45rem .6rem; cursor: pointer; }
.set-reset:hover { color: var(--ui-fg); }
.set-done { font: inherit; font-size: 1.04rem; font-weight: 600; background: var(--ui-fg); color: var(--ui-bg);
    border: 0; border-radius: 980px; padding: .5rem 1.3rem; cursor: pointer; }
.set-done:active { filter: brightness(.92); }

/* ── Groups as inset cards (iOS grouped list) ── */
.set-group { font-size: .8rem; text-transform: uppercase; letter-spacing: .06em; font-weight: 600;
    color: var(--ui-muted); margin: 1.3rem 1.5rem .5rem; }
.set-card { margin: 0 .85rem; background: var(--card-bg); border: 1px solid var(--card-border);
    border-radius: 16px; overflow: hidden; }
.set-card > .set-row + .set-row { border-top: 1px solid var(--row-divider); }
.set-row { display: flex; align-items: center; gap: 1rem; padding: .8rem 1.1rem; min-height: 54px; flex-wrap: wrap; }
.set-label { flex: 1 1 auto; min-width: 0; font-size: 1.04rem; }
.set-ctl { display: flex; align-items: center; gap: .8rem; flex: 1 1 auto; min-width: 0; justify-content: flex-end; }
.set-val { flex: 0 0 auto; min-width: 4rem; text-align: right; color: var(--ui-muted); font-variant-numeric: tabular-nums; font-size: 1rem; }
.set-update-card .set-update-check { min-block-size: 44px; max-inline-size: 100%; overflow-wrap: anywhere; }
.set-update-card .set-update-toggle { cursor: pointer; }
.set-update-card .set-update-toggle input { inline-size: 1.4rem; block-size: 1.4rem; accent-color: var(--ui-fg); }
.set-update-card .set-update-check:focus-visible, .set-update-card input:focus-visible { outline: 2px solid var(--ui-fg); outline-offset: 3px; }
.set-update-detail { display: block; color: var(--ui-muted); overflow-wrap: anywhere; margin-block-start: .22rem; }
.set-update-status:not(:empty) { padding: .25rem 1.1rem .7rem; color: var(--ui-muted); }
/* Round slider fine-tune buttons ‹ ›: step ±1 for manual adjustment. */
.step-btn { flex-shrink: 0; width: 2rem; height: 2rem; padding: 0; border: 0; border-radius: 50%;
    background: var(--seg-track); color: var(--ui-fg); font-size: 1.35rem; line-height: 1; cursor: pointer;
    display: inline-flex; align-items: center; justify-content: center; }
.step-btn:disabled { opacity: .3; cursor: default; }
.step-btn:active:not(:disabled) { background: rgba(128, 128, 128, .28); }
.set-hint { color: var(--ui-muted); font-size: .92rem; max-width: 11rem; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }

/* Sliders — a thin track + a large thumb (touch target). */
.set-ctl input[type=range] { -webkit-appearance: none; appearance: none; flex: 1 1 auto; min-width: 120px; max-width: 240px;
    height: 6px; border-radius: 3px; background: var(--slider-track); cursor: pointer; }
.set-ctl input[type=range]::-webkit-slider-thumb { -webkit-appearance: none; width: 26px; height: 26px;
    border-radius: 50%; background: #fff; border: .5px solid rgba(0, 0, 0, .12);
    box-shadow: 0 1px 4px rgba(0, 0, 0, .3); }
.set-ctl input[type=range]::-moz-range-thumb { width: 26px; height: 26px; border: .5px solid rgba(0, 0, 0, .12);
    border-radius: 50%; background: #fff; box-shadow: 0 1px 4px rgba(0, 0, 0, .3); }

/* Color picker — a round swatch. */
.set-ctl input[type=color] { width: 2.4rem; height: 2.4rem; padding: 0; border: 0; border-radius: 50%; cursor: pointer;
    background: transparent; box-shadow: inset 0 0 0 1px var(--card-border), 0 1px 3px rgba(0, 0, 0, .25); }
.set-ctl input[type=color]::-webkit-color-swatch-wrapper { padding: 0; }
.set-ctl input[type=color]::-webkit-color-swatch { border: 0; border-radius: 50%; }

/* Select — a soft pill with its own arrow (the native webkit one ignores the theme). */
.set-select { appearance: none; -webkit-appearance: none; font: inherit; font-size: 1rem; cursor: pointer;
    padding: .55rem 2.1rem .55rem .9rem; border: 0; border-radius: 10px;
    background-color: var(--seg-track); color: var(--ui-fg);
    background-image: url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='10' height='6'%3E%3Cpath d='M0 0l5 6 5-6z' fill='%23999'/%3E%3C/svg%3E");
    background-repeat: no-repeat; background-position: right .65rem center; }
.set-select option { background: var(--ui-bg); color: var(--ui-fg); }

/* Libraries in settings (P-010): a list row + a long-tap context menu. */
.lib-def { cursor: default; user-select: none; -webkit-user-select: none; -webkit-touch-callout: none; }
.lib-def.unavailable { opacity: .55; }
.lib-def-uri { color: var(--ui-muted); font-size: .85rem; margin-top: .15rem;
    overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.lib-menu { position: fixed; left: 50%; top: 50%; transform: translate(-50%, -50%); z-index: 61;
    min-width: 17rem; background: var(--sheet-bg); color: var(--ui-fg);
    -webkit-backdrop-filter: saturate(180%) blur(24px); backdrop-filter: saturate(180%) blur(24px);
    border: 1px solid var(--sheet-border); border-radius: 16px; overflow: hidden;
    box-shadow: 0 1rem 2.6rem rgba(0, 0, 0, .35);
    display: flex; flex-direction: column; animation: kavi-sheet-pop .2s cubic-bezier(.22, .61, .36, 1); }
.lib-menu button { font: inherit; font-size: 1.08rem; padding: .95rem 1.4rem; border: 0;
    background: transparent; color: var(--ui-fg); cursor: pointer; }
.lib-menu button:hover { background: rgba(128, 128, 128, .12); }
.lib-menu .lib-menu-del { color: #d23b3b; font-weight: 600; border-bottom: 1px solid var(--row-divider); }

/* Mobile font selection (Android/iOS): a field-button + an overlay picker over settings. */
.set-field { font: inherit; font-size: .9rem; cursor: pointer; padding: .42rem .85rem;
    border: 0; border-radius: 10px; background: var(--seg-track); color: var(--ui-fg); }
.picker-shade { position: fixed; inset: 0; z-index: 60; background: var(--ui-shade);
    -webkit-backdrop-filter: blur(3px); backdrop-filter: blur(3px); }
/* Pickers — proportional to the parent: 81vw×81vh = 90% of the settings panel,
   which is itself 90% of the window (one nested proportion on all screens). */
.picker-sheet { position: fixed; left: 50%; top: 50%; transform: translate(-50%, -50%); z-index: 61;
    width: 81vw; height: 81vh; display: flex; flex-direction: column;
    background: var(--sheet-bg); color: var(--ui-fg);
    -webkit-backdrop-filter: saturate(180%) blur(24px); backdrop-filter: saturate(180%) blur(24px);
    border: 1px solid var(--sheet-border); border-radius: 22px;
    box-shadow: 0 1rem 3rem rgba(0, 0, 0, .34); animation: kavi-sheet-pop .24s cubic-bezier(.22, .61, .36, 1); }
.picker-head { display: flex; align-items: center; gap: .6rem; padding: .8rem 1rem; border-bottom: 1px solid var(--row-divider); }
.picker-title { flex: 1; font-weight: 600; }
.picker-close { font: inherit; border: 0; border-radius: 50%; width: 2rem; height: 2rem;
    background: var(--seg-track); color: var(--ui-fg); cursor: pointer; }
.picker-list { overflow: auto; -webkit-overflow-scrolling: touch; padding: .3rem 0 .6rem; }
.picker-opt { display: block; width: 100%; text-align: left; font: inherit; font-size: 1rem;
    padding: .85rem 1.1rem; border: 0; background: transparent; color: var(--ui-fg); cursor: pointer; }
.picker-opt.on { font-weight: 700; }
.font-picker .picker-opt { position: relative; padding-right: 3rem; font-weight: 400; font-style: normal; }
.font-picker .picker-opt.on { background: var(--seg-track); font-weight: 400; outline: 1px solid var(--ui-muted); outline-offset: -1px; }
.font-check { position: absolute; right: 1.1rem; top: 50%; transform: translateY(-50%); }
.font-preview { padding: .8rem 1.1rem; font-weight: 400; font-style: normal; border-bottom: 1px solid var(--row-divider); }
.font-unavailable { display: block; color: var(--ui-muted); font-size: .8rem; margin-top: .3rem; }
.picker-foot { padding: .7rem 1.1rem 1rem; border-top: 1px solid var(--row-divider); }
.picker-foot .set-btn { width: 100%; }
.picker-opt:active { background: rgba(128, 128, 128, .18); }
/* Mobile color picker: a rectangular swatch-button + a palette grid in an overlay. */
.color-swatch { width: 3.2rem; height: 1.9rem; border: 0; border-radius: .35rem; cursor: pointer;
    box-shadow: inset 0 0 0 1px var(--card-border), 0 1px 3px rgba(0, 0, 0, .25); }
.color-grid { display: grid; grid-template-columns: repeat(8, 1fr); gap: .4rem; padding: 1rem 1.1rem 1.2rem;
    overflow: auto; }
.color-cell { aspect-ratio: 1; border: 0; border-radius: .25rem; cursor: pointer;
    box-shadow: inset 0 0 0 1px rgba(128, 128, 128, .3); }
.color-cell.on { box-shadow: 0 0 0 3px var(--ui-accent, #4a90d9), inset 0 0 0 1px rgba(128, 128, 128, .35); }

/* Text action buttons in cards (Add, Choose folder…). */
.set-btn { font: inherit; font-size: 1rem; font-weight: 500; background: var(--seg-track); color: var(--ui-fg);
    border: 0; border-radius: 10px; padding: .6rem 1.1rem; cursor: pointer; }
.set-btn:active { filter: brightness(.95); }
.set-btn.muted { color: var(--ui-muted); }

/* Segmented control (iOS): a recessed track + a "pill" for the active segment. */
.set-seg { display: inline-flex; background: var(--seg-track); border-radius: 10px; padding: 2px; }
.set-seg button.seg { font: inherit; font-size: .96rem; font-weight: 500; border: 0; background: transparent;
    color: var(--ui-fg); border-radius: 8px; padding: .5rem 1.05rem; cursor: pointer; transition: background .18s; }
.set-seg button.seg.on { background: var(--seg-thumb); color: var(--ui-fg); font-weight: 600;
    box-shadow: 0 1px 3px rgba(0, 0, 0, .16), 0 0 0 .5px rgba(0, 0, 0, .04); }

/* Narrow portrait settings: one joined column, never a clipped horizontal strip.
   Match both .set-ctl > .set-seg and the combined .set-ctl.set-seg form. */
@media (width < 640px) and (orientation: portrait) {
    .settings-sheet .set-row:has(.set-seg) { flex-direction: column; align-items: stretch; gap: .5rem; }
    .settings-sheet .set-row:has(.set-seg) > .set-label { flex: 0 1 auto; overflow-wrap: anywhere; }
    .settings-sheet .set-row:has(.set-seg) > .set-ctl { flex: 0 1 auto; inline-size: 100%; }
    .settings-sheet .set-seg { display: flex; flex-direction: column; align-items: stretch;
        inline-size: 100%; min-inline-size: 0; gap: 0; }
    .settings-sheet .set-seg > button.seg { flex: 0 1 auto; min-inline-size: 0;
        min-block-size: 44px; white-space: normal; overflow-wrap: anywhere;
        border-radius: 0; padding: .6rem .75rem; }
    .settings-sheet .set-seg > button.seg:first-child { border-radius: 8px 8px 0 0; }
    .settings-sheet .set-seg > button.seg:last-child { border-radius: 0 0 8px 8px; }
    .settings-sheet .set-seg > button.seg:disabled { opacity: .45; cursor: default; }
    .settings-sheet .set-seg > button.seg:focus-visible { outline: 2px solid var(--ui-fg); outline-offset: -2px; }
}

/* Background thumbnail gallery: an adaptive grid. */
.bg-gallery { display: grid; grid-template-columns: repeat(auto-fill, minmax(66px, 1fr)); gap: .6rem; margin: 0 .85rem .5rem; }
.bg-thumb { position: relative; aspect-ratio: 3 / 4; border-radius: 10px; box-shadow: inset 0 0 0 1px var(--card-border);
    background-size: cover; background-position: center; cursor: pointer; }
.bg-thumb.on { box-shadow: 0 0 0 3px var(--ui-fg); }
.bg-del { position: absolute; top: 3px; right: 3px; width: 1.35rem; height: 1.35rem; padding: 0; line-height: 1;
    border: 0; border-radius: 50%; background: rgba(0, 0, 0, .55); color: #fff; cursor: pointer; font-size: .78rem; }
.bg-del:hover { background: rgba(190, 30, 30, .9); }

/* Desktop: a center modal instead of the bottom sheet — 90% of the window (~5% margin from edges). */
@media (min-width: 640px) {
    .settings-sheet { left: 50%; right: auto; bottom: auto; top: 50%; transform: translate(-50%, -50%);
        width: 90vw; height: 90vh; max-height: 90vh; border-radius: 22px; border: 1px solid var(--sheet-border);
        animation: kavi-sheet-pop .24s cubic-bezier(.22, .61, .36, 1); }
    /* A SINGLE large control scale for wide screens: shared classes without a
       context prefix — settings, pickers and any future overlays
       look uniform across different font sizes. */
    .set-head { padding: .5rem 1.6rem 1rem; }
    .set-title { font-size: 1.6rem; }
    .set-group { font-size: .9rem; margin: 1.7rem 1.9rem .6rem; }
    .settings-sheet .set-card { margin: 0 1.2rem; }
    .set-row { min-height: 66px; padding: 1.05rem 1.6rem; }
    .set-label { font-size: 1.18rem; }
    .set-val { font-size: 1.16rem; min-width: 5rem; }
    .set-hint { font-size: 1.05rem; max-width: 22rem; }
    .set-seg button.seg { font-size: 1.08rem; padding: .65rem 1.55rem; }
    .set-select { font-size: 1.12rem; padding: .68rem 2.6rem .68rem 1.1rem; }
    .set-btn { font-size: 1.12rem; padding: .72rem 1.5rem; }
    .set-done { font-size: 1.16rem; padding: .62rem 1.7rem; }
    .set-reset { font-size: 1.12rem; }
    .set-ctl input[type=range] { min-width: 160px; max-width: 460px; height: 8px; }
    .set-ctl input[type=range]::-webkit-slider-thumb { width: 32px; height: 32px; }
    .set-ctl input[type=range]::-moz-range-thumb { width: 32px; height: 32px; }
    .set-ctl input[type=color] { width: 2.8rem; height: 2.8rem; }
    /* Overlay pickers (font, color, folders) — the same scale. */
    .picker-head { padding: 1rem 1.4rem; }
    .picker-title { font-size: 1.18rem; }
    .picker-close { width: 2.5rem; height: 2.5rem; font-size: 1.05rem; }
    .picker-opt { font-size: 1.14rem; padding: 1.05rem 1.45rem; min-height: 56px; }
    .picker-foot { padding: .9rem 1.4rem 1.2rem; }
    /* Quick panel on touch screens: round buttons larger for a finger. */
    .menu-sheet .menu-row button { font-size: 1.7rem; width: 3.9rem; height: 3.9rem; padding: 0; }
    .menu-ico-svg { width: 2rem; height: 2rem; }
    .menu-title { font-size: 1.05rem; }
    /* Table of contents — the same large scale as settings. */
    .toc-sheet .set-card { margin: 0 1.2rem; }
    .toc-item { font-size: 1.2rem; padding: 1.05rem 1.6rem; min-height: 62px; }
    .toc-page { font-size: 1.12rem; }
    .toc-empty { font-size: 1.18rem; }
}
@keyframes kavi-sheet-pop { from { opacity: 0; transform: translate(-50%, -47%) scale(.97); }
    to { opacity: 1; transform: translate(-50%, -50%) scale(1); } }

"#
    };
}

pub(super) use css;
