//! Reader stylesheet declarations.

macro_rules! css {
    () => {
        r#"/* The header with page numbers sits on the book background — content colors, not UI. */
.reader-header {
    position: relative;
    display: flex; justify-content: space-between; align-items: center;
    flex: 0 0 auto;
    padding: .35rem 1.25rem; border-bottom: 1px solid var(--divider-color, var(--content-line));
    background: transparent; color: var(--header-color);
    font-size: calc(.82rem * var(--header-scale, 1)); font-variant-numeric: tabular-nums;
}
/* Paint over the existing 1px divider, extending one pixel on each side. */
.rh-progress {
    position: absolute; left: 0; bottom: -2px; width: 100%; height: 3px;
    background: var(--divider-color, var(--content-line)); pointer-events: none;
    transform-origin: left center; transform: scaleX(var(--reading-progress, 0));
}
.reader-header[data-kavi-progress-mode="spread"] .rh-progress { left: 50%; width: 50%; }
/* Native scroll geometry drives paint without another counter or IPC stream.
   An inactive timeline (a ready book shorter than one viewport) keeps scale 1. */
@supports (animation-timeline: scroll(root block)) {
    @keyframes reader-scroll-progress { from { transform: scaleX(0); } to { transform: scaleX(1); } }
    .reader.scroll .rh-progress[data-kavi-scroll-ready="true"] {
        transform: scaleX(1);
        animation: reader-scroll-progress auto linear both;
        animation-timeline: scroll(root block);
    }
}
/* Spread (2 pages): halves of the header. The outer edge — the number, the inner
   (at the spine) — the book title on the left and the current chapter on the right; the inner edges
   are offset from the center by half a spine (--gutter), long lines are truncated. */
.rh-half { flex: 1 1 0; min-width: 0; display: flex; justify-content: space-between;
    align-items: baseline; gap: 1rem; }
/* The inner edges (title/chapter near the center) are offset from the middle by another ~10
   characters — otherwise on devices with a notch/"monobrow" the text near the center gets clipped. */
.rh-half:first-of-type { padding-right: calc(var(--gutter) / 2 + 10ch); }
.rh-half:last-of-type { padding-left: calc(var(--gutter) / 2 + 10ch); }
.rh-num { flex-shrink: 0; }
/* The author name in place of the left page's outer number — bold, like the book
   title (the chapter on the right stays regular); does not push the title. */
.rh-author { flex-shrink: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis;
    white-space: nowrap; font-weight: 700; }
/* Clock + battery to the right of the page number. */
.rh-status { display: inline-flex; align-items: center; gap: .55rem; margin-left: .9rem; }
.rh-batt-wrap { display: inline-flex; align-items: center; gap: .3rem; }
.rh-batt { position: relative; display: inline-block; width: 22px; height: 11px;
    border: 1px solid currentColor; border-radius: 2.5px; opacity: .9; }
.rh-batt::after { content: ""; position: absolute; right: -4px; top: 2px; width: 3px; height: 5px;
    background: currentColor; border-radius: 0 1.5px 1.5px 0; }
#kavi-batt-fill { position: absolute; left: 1px; top: 1px; bottom: 1px; width: 0;
    background: currentColor; border-radius: 1px; }
/* Empty clock/percentage spans (before the status JS fills them) must occupy the
   same line box as filled ones: otherwise the header grows by 2px and #kavi-pages
   shrinks, and the geometry observer schedules a second, pointless pagination. */
#kavi-clock:empty::before, #kavi-batt-pct:empty::before { content: "\00a0"; }
.rh-inner { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; min-width: 0; }
/* The book title at the spine — bold (the chapter on the right stays regular). */
.rh-half:first-of-type .rh-inner { font-weight: 700; }

.page {
    max-width: 42rem; margin: 0 auto; padding: 2.5rem 1.25rem 6rem;
    line-height: var(--line-height, 1.62); text-align: justify; hyphens: auto;
    font-family: var(--font-body);
}
/* Scroll: the text occupies the whole canvas, margins are set by settings. */
.reader.scroll .viewport .page { max-width: none; margin: 0; padding: var(--m-top) var(--m-right) var(--m-bottom) var(--m-left); }
/* Semantic geometry comes from ebook_engine::style::reader. */
:where(.page) blockquote, .page p.in-cite { color: var(--content-muted); }
.page .kavi-cont { margin-top: 0 !important; }
.page img.block-img { display: block; max-width: 100%; height: auto; margin: 1.2rem auto; }
.page img.inline-img { display: inline; height: auto; vertical-align: middle; margin: 0 .25em; }
.page img { max-width: 100%; max-height: 100dvh; height: auto; object-fit: contain; }
.reader .page img, .reader .kavi-content img { -webkit-user-drag: none; -webkit-touch-callout: none; }
.page .book-cover-frame { display: block !important; margin: 0 !important; padding: 0 !important; border: 0 !important;
    width: 100% !important; min-width: 0 !important; max-width: none !important;
    height: auto !important; min-height: 0 !important; max-height: none !important; }
.page img.book-cover { display: block; margin: 0 !important; padding: 0 !important; border: 0 !important;
    width: 100%; max-height: none; object-fit: contain; object-position: center; }
.page a { color: inherit; text-decoration: underline dotted; }
.page a.note-ref, .page .notes { color: var(--note-color); }
.page a.note-ref { text-decoration: none; }
.page table:has(img) { width: 100%; table-layout: fixed; }
.page th, .page td { border-color: var(--content-line); }
.page th { background: rgba(128, 128, 128, .08); }

/* Paged mode: Rust-prepared bounded fragments in #kavi-pages. */
/* Text selection in a spread is disabled: an accidental selection from a slightly
   diagonal drag blocked tap page-turns ("they're selecting text — we don't turn").
   touch-action: none disables the browser's built-in gesture detection — without it
   WebKitGTK holds back pointerdown during a drag (the swipe got a zero anchor). */
.reader.paged #kavi-pages { user-select: none; -webkit-user-select: none; touch-action: none; }
/* Slicing determinism: the Rust computation doesn't know about hyphenation, so in a
   spread hyphenation is off (T-006); otherwise the webview packs lines differently than computed,
   and the bottom of the page is either empty or cuts off a line. In scroll mode hyphens: auto. */
.reader.paged .page { hyphens: none; }
.reader.paged #kavi-pages {
    flex: 1 1 auto; min-height: 0;
    display: flex; gap: var(--gutter); justify-content: center;
    padding: var(--m-top) var(--m-right) var(--m-bottom) var(--m-left); overflow: hidden;
}
.kavi-col { display: flex; flex-direction: column; overflow: hidden; }
.reader.paged #kavi-pages[data-kavi-content="fixed"] { align-items: center; }
.reader.paged #kavi-pages[data-kavi-content="fixed"] .kavi-col { align-items: center; justify-content: center; position: relative; }
/* Sharp zoom overlay: a host-sized canvas of ONLY the visible window, laid over the
   CSS-scaled fit base (see zoom.rs). Bounds GPU/memory to one screen at any zoom,
   instead of compositing the whole page rendered at the zoom scale (which froze the
   device). pointer-events:none so pans/taps fall through to the gesture layer. */
.kavi-pdf-zoomsharp { position: absolute; top: 0; left: 0; pointer-events: none; background: #fff; }
.kavi-pdf-page { position: relative; flex: 0 0 auto; overflow: hidden; background: #fff;
    transform-origin: center center; will-change: transform;
    box-shadow: 0 .35rem 1.8rem rgba(0, 0, 0, .22); }
.kavi-pdf-img { display: block; width: 100%; height: 100%; object-fit: contain; user-select: none; -webkit-user-select: none; pointer-events: none; }
.kavi-pdf-textLayer { position: absolute; inset: 0; overflow: hidden; line-height: 1;
    user-select: none; -webkit-user-select: none; touch-action: none; forced-color-adjust: none; transform-origin: 0 0; }
.kavi-pdf-textLayer { --scale-round-x: 1px; --scale-round-y: 1px; }
/* While zoomed the text layer is a DIV that the engine RE-RASTERISES at the zoom
   scale; on a DPR-3 screen that one layer is hundreds of MB of GPU memory and hangs
   the device (measured 268 MB Graphics). Hide it when zoomed -- the sharp visible-
   region overlay carries the readable text, and the base image is a texture that the
   GPU scales for free. .kavi-pdf-zoomed is toggled on the page node by zoom.js. */
/* While zoomed we scale ONLY the leaf .kavi-pdf-img (a GPU texture the engine samples
   for free, like the gallery), never the page div. So drop the div's box-shadow (a
   ~115px blur at 4x that Skia re-rasterises on the Mali GPU -> hard freeze) and its
   overflow clip (the column still clips to the screen), and move will-change onto the
   image, which is now the only animated layer. */
.kavi-pdf-page.kavi-pdf-zoomed { box-shadow: none; overflow: visible; will-change: auto; }
/* NO will-change on the scaled image: will-change promotes it to its own composited
   layer that the GPU rasterises at the FULL transformed size (a 4 MP page at 4x is
   ~64 MP / ~256 MB), which the weak Mali GPU cannot allocate -> "BAD ALLOC from
   gles_texture_egl_image" in logcat -> the frame never renders -> hard freeze. Without
   will-change the image is a sampled texture drawn into the screen-sized column layer
   (clipped to the viewport), so the rastered area stays bounded to the screen. */
.kavi-pdf-page.kavi-pdf-zoomed .kavi-pdf-img { transform-origin: center center; }
.kavi-pdf-page.kavi-pdf-zoomed .kavi-pdf-textLayer { display: none; }
/* Blend whole raster surfaces against the existing reader backdrop. White is
   multiply's neutral paper; inverted white is screen's neutral night paper.
   Keep JPEG/source colors immutable, including pre-rendered neighbour pages. */
@supports (mix-blend-mode: multiply) {
    .kavi-pdf-page, .kavi-pdf-zoomsharp { mix-blend-mode: multiply; }
    .reader.content-dark .kavi-pdf-page, .reader.content-dark .kavi-pdf-zoomsharp {
        filter: invert(1); mix-blend-mode: screen;
    }
    /* A blended zoom tile cannot erase an underlying fit image with white:
       hide that base while retaining its geometry/decoded image for drawImage. */
    .kavi-pdf-page.kavi-pdf-zoomed,
    .kavi-pdf-col:has(> .kavi-pdf-zoomsharp) > .kavi-pdf-page { visibility: hidden; }
}
.reader.paged #kavi-pages[data-kavi-content="fixed"].kavi-selecting { touch-action: auto; }
.reader.paged #kavi-pages[data-kavi-content="fixed"].kavi-selecting .kavi-pdf-textLayer {
    user-select: text; -webkit-user-select: text; touch-action: auto; -webkit-touch-callout: default;
}
.reader.paged #kavi-pages[data-kavi-content="fixed"] .kavi-pdf-find-hit { background: rgba(255, 210, 0, .45); }
.reader.paged #kavi-pages[data-kavi-content="fixed"] .kavi-pdf-find-current { background: rgba(255, 140, 0, .7); }
.kavi-pdf-textLayer span, .kavi-pdf-textLayer br { position: absolute; color: transparent;
    white-space: pre; cursor: text; transform-origin: 0 0; }
.kavi-pdf-textLayer { --text-scale-factor: calc(var(--total-scale-factor) * var(--min-font-size));
    --min-font-size-inv: calc(1 / var(--min-font-size)); }
.kavi-pdf-textLayer span { font-size: calc(var(--text-scale-factor) * var(--font-height));
    transform: rotate(var(--rotate, 0deg)) scaleX(var(--scale-x, 1)) scale(var(--min-font-size-inv)); }
.pdf-find-bar {
    position: fixed; left: 50%; top: 2.35rem; transform: translateX(-50%); z-index: 6;
    display: flex; align-items: center; flex-wrap: wrap; justify-content: center; gap: .4rem; max-width: min(42rem, 94vw);
    padding: .45rem .55rem; border: 1px solid var(--sheet-border); border-radius: 12px;
    background: var(--sheet-bg); color: var(--ui-fg);
    -webkit-backdrop-filter: saturate(180%) blur(18px); backdrop-filter: saturate(180%) blur(18px);
    box-shadow: 0 .55rem 1.4rem rgba(0, 0, 0, .24);
}
.pdf-find-input {
    flex: 1 1 12rem; min-width: 0; max-width: 22rem; padding: .45rem .65rem; border-radius: 8px;
    border: 1px solid var(--ui-line); background: var(--ui-bg); color: var(--ui-fg); font: inherit;
}
.pdf-find-bar button {
    min-width: 2rem; height: 2rem; border: 0; border-radius: 999px;
    background: var(--seg-track); color: var(--ui-fg); font: inherit; cursor: pointer;
}
.pdf-find-bar button:disabled { opacity: .38; cursor: default; }
.pdf-find-count { min-width: 4.2rem; text-align: center; color: var(--ui-muted); font-variant-numeric: tabular-nums; }
.kavi-content { max-width: none !important; margin: 0 !important; padding: 0 !important; font-family: var(--font-body); }
.kavi-foot { border-color: var(--divider-color, var(--content-line)); color: var(--note-color); }
.kavi-foot:empty { display: none; } /* a strip without footnotes — without a dangling divider line */
.kavi-content p.kavi-cont { text-indent: 0; } /* continuation of a split paragraph — without a first-line indent */
/* A paragraph cut off by the page boundary (continues on the next one): its
   last visible line is the middle of the paragraph, we stretch it to width. Only
   the stretching of spaces in the line changes — this adds no vertical spacing. */
.kavi-content p.kavi-split { text-align-last: justify; }

"#
    };
}

pub(super) use css;
