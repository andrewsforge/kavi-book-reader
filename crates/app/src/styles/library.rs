//! Library stylesheet declarations.

macro_rules! css {
    () => {
        r#"/* ───────────────────────── Library ───────────────────────── */
.calibre-search { display:flex; flex-wrap:wrap; align-items:center; gap:.6rem; padding:.6rem 1.2rem; min-width:0; flex-shrink:0; }
.calibre-search label { font-size:1rem; }
.calibre-search input { flex:1 1 15rem; min-width:0; max-width:100%; box-sizing:border-box; min-height:48px;
    font:inherit; padding:.65rem .8rem; color:var(--ui-fg); background:var(--card-bg); border:1px solid var(--card-border); border-radius:.6rem; }
.calibre-search input:focus-visible { outline:2px solid var(--ui-fg); outline-offset:2px; }
.lib-search-status { padding:.5rem .9rem; overflow-wrap:anywhere; }
.library-shade { position: fixed; inset: 0; z-index: 49; background: var(--ui-shade);
    -webkit-backdrop-filter: blur(3px); backdrop-filter: blur(3px); touch-action: none; }
.library { position: fixed; left: 0; right: 0; bottom: 0; z-index: 50;
    height: 88vh; max-height: 88vh; background: var(--sheet-bg); color: var(--ui-fg);
    -webkit-backdrop-filter: saturate(180%) blur(24px); backdrop-filter: saturate(180%) blur(24px);
    border-top: 1px solid var(--sheet-border); border-radius: 22px 22px 0 0;
    box-shadow: 0 -1.2rem 3rem rgba(0, 0, 0, .26); overflow: hidden;
    display: flex; flex-direction: column;
    animation: kavi-sheet-up .3s cubic-bezier(.22, .61, .36, 1); }
@media (min-width: 640px) {
    .library { left: 50%; right: auto; bottom: auto; top: 50%; transform: translate(-50%, -50%);
        width: 90vw; height: 90vh; max-height: 90vh; border-radius: 22px; border: 1px solid var(--sheet-border);
        animation: kavi-sheet-pop .24s cubic-bezier(.22, .61, .36, 1); }
}
.lib-bar { display: flex; flex: 0 0 auto; flex-direction: column; gap: .4rem; padding: .7rem 1rem;
    border-bottom: 1px solid var(--ui-line); background: var(--ui-panel); }
.lib-bar-actions { display: flex; flex-wrap: wrap; align-items: center; gap: .5rem; }
.lib-status-row { display: flex; align-items: center; gap: .6rem; min-height: 1.9rem; }
.lib-bar-actions strong { font-size: 1.05rem; }
.lib-bar-actions button { font: inherit; padding: .55rem 1rem; border: 1px solid var(--ui-line);
    border-radius: .6rem; background: transparent; color: var(--ui-fg); cursor: pointer; }
.lib-bar-actions button.seg.on { background: var(--ui-fg); color: var(--ui-bg); border-color: var(--ui-fg); }
.library-content { display: contents; }
/* Calibre chrome stays reachable while one native scroller owns the controls,
   sources and content. Physical/SMB keep their existing independent scrollers. */
.library.calibre-library { height:90vh; max-height:90vh; height:90dvh; max-height:90dvh; }
.library.calibre-library .lib-bar-actions { display:grid; grid-template-columns:minmax(0,1fr) auto auto; }
.library.calibre-library .lib-bar-actions strong { display:block; min-width:0; overflow:hidden; text-overflow:ellipsis; white-space:nowrap; }
.library.calibre-library .lib-bar-actions button { min-height:44px; width:auto; padding:.5rem .65rem; }
.calibre-browser { display:block; flex:1; min-height:0; min-width:0; overflow-y:auto; overflow-x:hidden;
    overscroll-behavior:contain; touch-action:pan-y; scroll-padding-block:.7rem; }
.calibre-controls { display:flex; flex-wrap:wrap; gap:.45rem; padding:.7rem 1.2rem 0; }
.calibre-controls button { flex:1 1 8rem; min-width:0; min-height:44px; font:inherit; padding:.55rem .7rem;
    border:1px solid var(--ui-line); border-radius:.6rem; background:transparent; color:var(--ui-fg); cursor:pointer; overflow-wrap:anywhere; }
.calibre-controls button.on { background:var(--ui-fg); color:var(--ui-bg); border-color:var(--ui-fg); }
.calibre-library button:focus-visible { outline:2px solid var(--ui-fg); outline-offset:2px; }
.calibre-browser .calibre-search { display:grid; grid-template-columns:minmax(0,1fr) auto; }
.calibre-browser .calibre-search label { grid-column:1 / -1; }
.calibre-browser .calibre-search button { min-height:48px; }
.calibre-browser .lib-body { display:block; overflow:visible; }
.calibre-browser :is(.lib-folders,.lib-shelves) { overflow:visible; }
.calibre-browser .lib-switch { display:grid; grid-template-columns:repeat(auto-fit,minmax(min(8.5rem,100%),1fr)); }
.calibre-browser .lib-sq { min-width:0; width:100%; max-width:none; }
.calibre-browser .lib-path { flex-wrap:wrap; }
.calibre-browser .lib-crumb { white-space:normal; overflow-wrap:anywhere; }
@media (max-width:600px) {
    .calibre-controls { padding-inline:.7rem; }
    .calibre-browser :is(.calibre-search,.lib-switch,.lib-folders,.lib-shelves) { padding-inline:.7rem; }
}
.lib-body { flex: 1; min-height: 0; min-width: 0; display: flex; overflow: hidden; }
.library :is(.lib-shelves, .lib-authors, .lib-folders, .lib-letters) {
    min-height: 0; min-width: 0; overscroll-behavior: contain; touch-action: pan-y; }
/* Alphabetic index — large touch targets. */
.lib-letters { display: flex; flex-direction: column; gap: .15rem; padding: .5rem .35rem; overflow: auto;
    border-right: 1px solid var(--ui-line); }
.lib-letters button { border: 0; background: transparent; color: var(--ui-muted); cursor: pointer;
    font: inherit; font-size: 1.05rem; min-width: 2.4rem; min-height: 2.4rem; border-radius: .6rem; }
.lib-letters button:hover { color: var(--ui-fg); background: rgba(128, 128, 128, .15); }
/* SMB library form and input fields (P-011). */
.lib-form { position: fixed; left: 50%; top: 50%; transform: translate(-50%, -50%); z-index: 61;
    width: min(34rem, 92vw); background: var(--sheet-bg); color: var(--ui-fg);
    -webkit-backdrop-filter: saturate(180%) blur(24px); backdrop-filter: saturate(180%) blur(24px);
    border: 1px solid var(--sheet-border); border-radius: 18px; overflow: hidden;
    box-shadow: 0 1rem 2.6rem rgba(0, 0, 0, .35); padding: .6rem 0 1rem;
    animation: kavi-sheet-pop .2s cubic-bezier(.22, .61, .36, 1); }
/* The share browser needs more room than the connection form. */
.lib-form.browse { width: min(46rem, 94vw); max-height: 84vh; display: flex; flex-direction: column; }
.lib-form-title { font-size: 1.25rem; font-weight: 700; padding: .6rem 1.4rem .4rem; }
.lib-form .set-row { min-height: 62px; }
.lib-input { width: min(18rem, 56vw); padding: .7rem .95rem; font-size: 1rem; }
.lib-form-actions { display: flex; justify-content: flex-end; gap: .6rem; padding: .7rem 1.2rem 0; }

/* Library properties: URI/path with wrapping. */
.lib-props-uri { color: var(--ui-muted); font-size: .98rem; overflow-wrap: anywhere; text-align: right; }

/* Connection test and share browser (T-006). */
.lib-test-ok { color: #2e9e44; font-size: 1rem; }
.lib-test-err { color: #d23b3b; font-size: 1rem; overflow-wrap: anywhere; }
.calibre-form { max-height: 88vh; overflow-y: auto; overscroll-behavior: contain; }
.calibre-form :is(.lib-test-ok, .lib-test-err) { margin: .5rem 1.1rem; padding: .8rem 1rem;
    border: 1px solid currentColor; border-radius: .7rem; line-height: 1.4; }
.calibre-transport { color: var(--ui-muted); font-size: .9rem; overflow-wrap: anywhere; margin-top: .2rem; }
.calibre-form .lib-form-actions { flex-wrap: wrap; justify-content: center; }
.lib-browse { max-height: 62vh; overflow-y: auto; overscroll-behavior: contain; touch-action: pan-y;
    display: flex; flex-direction: column; padding: .2rem .7rem; }
.lib-browse-item { font: inherit; font-size: 1.18rem; text-align: left; padding: .85rem 1rem;
    background: transparent; border: 0; border-radius: 10px; color: var(--ui-fg); cursor: pointer; }
.lib-browse-item:hover { background: rgba(128, 128, 128, .12); }
.lib-browse-item.up { color: var(--ui-muted); }

/* Network sync progress (T-006): a counter + a thin bar. */
.lib-sync { display: flex; align-items: center; gap: .6rem; }
.lib-sync-phase { color: var(--ui-fg); font-size: .95rem; font-weight: 600; }
.lib-sync-num { color: var(--ui-muted); font-variant-numeric: tabular-nums; font-size: .95rem; }
.lib-sync-bar { width: 9rem; height: 6px; border-radius: 3px; background: var(--slider-track); overflow: hidden; }
.lib-sync-fill { height: 100%; background: var(--ui-fg); border-radius: 3px; transition: width .25s; }

/* Network library status: offline/scan error (P-011). */
.lib-offline { color: #d23b3b; font-size: .95rem; padding: .15rem .6rem;
    border: 1px solid rgba(210, 59, 59, .4); border-radius: 980px; }

/* Library switcher (P-010): rounded squares with an icon, a wrapping
   row (without horizontal scroll), the active one — a border. */
.lib-switch { display: flex; flex-shrink: 0; flex-wrap: wrap; gap: .7rem; padding: .75rem 1.2rem 0; }
.lib-sq { display: flex; flex-direction: column; align-items: center; justify-content: center;
    gap: .25rem; min-width: 8.5rem; max-width: 14rem; height: 5.6rem; padding: 0 .9rem;
    border-radius: 16px; cursor: pointer;
    font: inherit; color: var(--ui-fg);
    background: var(--card-bg); border: 1.5px solid var(--card-border);
    transition: transform .12s, border-color .15s, background .15s; }
.lib-sq:hover { background: var(--seg-track); }
.lib-sq:active { transform: scale(.95); }
.lib-sq.on { border-color: var(--ui-fg); background: var(--seg-track); }
.lib-sq.unavailable { opacity: .45; cursor: default; }
.lib-sq-icon { color: var(--ui-muted); }
.lib-sq.on .lib-sq-icon { color: var(--ui-fg); }
.lib-sq-name { font-size: .92rem; max-width: 12rem; overflow: hidden;
    text-overflow: ellipsis; white-space: nowrap; }
.lib-sq-name.calibre-host { white-space: normal; overflow-wrap: anywhere; flex-shrink: 0; }
.lib-sq:has(.calibre-host) { height: auto; min-height: 5.6rem; padding-block: .65rem; }
/* Type of a non-local library: smb://host etc. (T-006). */
.lib-sq-uri { font-size: .78rem; color: var(--ui-muted); max-width: 12rem;
    overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }

/* Bookshelves: large covers facing out, under the rows — a wooden shelf board. */
.lib-shelves { flex: 1; overflow-y: auto; overflow-x: hidden; padding: 1.4rem 1.2rem 2.5rem; align-content: start;
    display: grid; grid-template-columns: repeat(auto-fill, minmax(138px, 1fr)); gap: 2.3rem 1.4rem; }
.lib-book { position: relative; cursor: pointer; padding-bottom: 14px;
    -webkit-tap-highlight-color: transparent; }
.lib-cover { position: relative; width: 100%; aspect-ratio: 2 / 3;
    background-size: cover; background-position: center; background-color: #cfc6b8;
    border-radius: 2px 4px 4px 2px;
    box-shadow: 0 8px 13px rgba(0, 0, 0, .42), inset 3px 0 5px rgba(0, 0, 0, .22);
    transition: transform .15s; }
.lib-book:hover .lib-cover { transform: translateY(-5px); }
/* Keep selection light outside the illustration; stop its lower spill before
   the caption/date and shelf. This uses the existing two-card gesture state. */
.lib-cover::before { content: ""; position: absolute; inset: 0; z-index: 1;
    border: 1px solid #e0bd6e; border-radius: inherit;
    border-image: linear-gradient(135deg in oklab, #ffe4aa, #e0bd6e 38%, #b87932 72%, #f4dca0) 1;
    box-shadow: 0 0 5px 1px rgba(255, 224, 164, .65), 0 0 15px 4px rgba(218, 162, 71, .32);
    clip-path: inset(-20px -20px 0 -20px); pointer-events: none; opacity: 0; }
.lib-book[data-kavi-actions=true] .lib-cover::before { opacity: 1; }
/* The shelf board under the book: wider than the cover, overlaps the gap — neighbors form a continuous shelf. */
.lib-cover::after { content: ""; position: absolute; left: -.7rem; right: -.7rem; bottom: -14px; height: 13px;
    background: linear-gradient(#a07a4c 0, #7a5733 55%, #5c4123 100%);
    border-radius: 0 0 2px 2px; box-shadow: 0 5px 7px rgba(0, 0, 0, .4); }
/* A book without a cover: a placeholder "antique leather tome with golden
   fittings" — inline SVG (leather, an embossed golden frame, corner fittings
   with rivets, a central medallion, clasp fasteners). */
.lib-cover-empty { background-color: #3a2412; background-image: url("data:image/svg+xml,%3Csvg%20xmlns=%22http://www.w3.org/2000/svg%22%20width=%22220%22%20height=%22330%22%20viewBox=%220%200%20220%20330%22%3E%20%3Cdefs%3E%20%3CradialGradient%20id=%22lth%22%20cx=%2250%25%22%20cy=%2238%25%22%20r=%2285%25%22%3E%20%3Cstop%20offset=%220%22%20stop-color=%22%236b4423%22/%3E%3Cstop%20offset=%2255%25%22%20stop-color=%22%2352301a%22/%3E%3Cstop%20offset=%22100%25%22%20stop-color=%22%232e1a0d%22/%3E%20%3C/radialGradient%3E%20%3ClinearGradient%20id=%22au%22%20x1=%220%22%20y1=%220%22%20x2=%221%22%20y2=%221%22%3E%20%3Cstop%20offset=%220%22%20stop-color=%22%23f7e08a%22/%3E%3Cstop%20offset=%2245%25%22%20stop-color=%22%23d4af37%22/%3E%3Cstop%20offset=%22100%25%22%20stop-color=%22%238a6914%22/%3E%20%3C/linearGradient%3E%20%3ClinearGradient%20id=%22au2%22%20x1=%221%22%20y1=%220%22%20x2=%220%22%20y2=%221%22%3E%20%3Cstop%20offset=%220%22%20stop-color=%22%23f7e08a%22/%3E%3Cstop%20offset=%2250%25%22%20stop-color=%22%23c9a22e%22/%3E%3Cstop%20offset=%22100%25%22%20stop-color=%22%237a5c10%22/%3E%20%3C/linearGradient%3E%20%3ClinearGradient%20id=%22spn%22%20x1=%220%22%20y1=%220%22%20x2=%221%22%20y2=%220%22%3E%20%3Cstop%20offset=%220%22%20stop-color=%22%231d1007%22/%3E%3Cstop%20offset=%22100%25%22%20stop-color=%22%2346291433%22/%3E%20%3C/linearGradient%3E%20%3C/defs%3E%20%3Crect%20width=%22220%22%20height=%22330%22%20fill=%22url(%23lth)%22/%3E%20%3Crect%20x=%220%22%20y=%220%22%20width=%2216%22%20height=%22330%22%20fill=%22url(%23spn)%22/%3E%20%3Cg%20stroke=%22url(%23au)%22%20fill=%22none%22%3E%20%3Crect%20x=%2224%22%20y=%2214%22%20width=%22182%22%20height=%22302%22%20stroke-width=%222.6%22%20rx=%223%22/%3E%20%3Crect%20x=%2231%22%20y=%2221%22%20width=%22168%22%20height=%22288%22%20stroke-width=%221.1%22%20rx=%222%22/%3E%20%3C/g%3E%20%3Cg%20fill=%22url(%23au)%22%20stroke=%22%236e510e%22%20stroke-width=%22.8%22%3E%20%3Cpath%20d=%22M24%2014%20h44%20l-14%2014%20h-19%20v19%20l-14%2014%20z%22/%3E%20%3Cpath%20d=%22M206%2014%20h-44%20l14%2014%20h19%20v19%20l14%2014%20z%22/%3E%20%3Cpath%20d=%22M24%20316%20h44%20l-14%20-14%20h-19%20v-19%20l-14%20-14%20z%22/%3E%20%3Cpath%20d=%22M206%20316%20h-44%20l14%20-14%20h19%20v-19%20l14%20-14%20z%22/%3E%20%3C/g%3E%20%3Cg%20fill=%22%233a240f%22%3E%20%3Ccircle%20cx=%2236%22%20cy=%2226%22%20r=%222.6%22/%3E%3Ccircle%20cx=%2256%22%20cy=%2226%22%20r=%222.6%22/%3E%3Ccircle%20cx=%2236%22%20cy=%2246%22%20r=%222.6%22/%3E%20%3Ccircle%20cx=%22194%22%20cy=%2226%22%20r=%222.6%22/%3E%3Ccircle%20cx=%22174%22%20cy=%2226%22%20r=%222.6%22/%3E%3Ccircle%20cx=%22194%22%20cy=%2246%22%20r=%222.6%22/%3E%20%3Ccircle%20cx=%2236%22%20cy=%22304%22%20r=%222.6%22/%3E%3Ccircle%20cx=%2256%22%20cy=%22304%22%20r=%222.6%22/%3E%3Ccircle%20cx=%2236%22%20cy=%22284%22%20r=%222.6%22/%3E%20%3Ccircle%20cx=%22194%22%20cy=%22304%22%20r=%222.6%22/%3E%3Ccircle%20cx=%22174%22%20cy=%22304%22%20r=%222.6%22/%3E%3Ccircle%20cx=%22194%22%20cy=%22284%22%20r=%222.6%22/%3E%20%3C/g%3E%20%3Cg%20transform=%22translate(115%20165)%22%3E%20%3Cpath%20d=%22M0%20-46%20L13%20-13%20L46%200%20L13%2013%20L0%2046%20L-13%2013%20L-46%200%20L-13%20-13%20Z%22%20fill=%22none%22%20stroke=%22url(%23au)%22%20stroke-width=%222.2%22/%3E%20%3Cpath%20d=%22M0%20-30%20L9%20-9%20L30%200%20L9%209%20L0%2030%20L-9%209%20L-30%200%20L-9%20-9%20Z%22%20fill=%22url(%23au2)%22%20stroke=%22%236e510e%22%20stroke-width=%22.8%22/%3E%20%3Ccircle%20r=%227%22%20fill=%22%2352301a%22%20stroke=%22url(%23au)%22%20stroke-width=%221.6%22/%3E%20%3C/g%3E%20%3Cg%20stroke=%22url(%23au)%22%20stroke-width=%221.4%22%20fill=%22none%22%3E%20%3Cpath%20d=%22M70%2092%20q45%20-26%2090%200%22%20/%3E%20%3Cpath%20d=%22M70%20238%20q45%2026%2090%200%22%20/%3E%20%3C/g%3E%20%3Cg%20fill=%22url(%23au)%22%20stroke=%22%236e510e%22%20stroke-width=%22.7%22%3E%20%3Crect%20x=%22198%22%20y=%22142%22%20width=%2216%22%20height=%2214%22%20rx=%222.5%22/%3E%20%3Crect%20x=%22198%22%20y=%22174%22%20width=%2216%22%20height=%2214%22%20rx=%222.5%22/%3E%20%3C/g%3E%20%3Ccircle%20cx=%22206%22%20cy=%22149%22%20r=%222%22%20fill=%22%233a240f%22/%3E%20%3Ccircle%20cx=%22206%22%20cy=%22181%22%20r=%222%22%20fill=%22%233a240f%22/%3E%20%3C/svg%3E");
    background-size: cover; background-position: center; }
/* The "Read" shelf: the caption (author + date of last opening) sits BETWEEN
   the cover and the shelf board — the board moves from the cover bottom to the card bottom. */
.lib-book.recent .lib-cover::after { content: none; }
/* The grid row equalizes card heights (align stretch): a card is a flex
   column, the caption zone stretches, the DATE is pinned to the bottom with margin-top:auto —
   across all books in the row dates are on one line above the board, the row's caption height is
   set by the tallest one (a short author leaves a gap between the name and the date). */
.lib-book.recent { padding-bottom: 14px; display: flex; flex-direction: column; }
.lib-book.recent .lib-cover { flex-shrink: 0; }
.lib-book.recent::after { content: ""; position: absolute; left: -.7rem; right: -.7rem; bottom: 0; height: 13px;
    background: linear-gradient(#a07a4c 0, #7a5733 55%, #5c4123 100%);
    border-radius: 0 0 2px 2px; box-shadow: 0 5px 7px rgba(0, 0, 0, .4); }
.lib-meta { padding: .45rem .15rem .55rem; text-align: center;
    flex: 1; display: flex; flex-direction: column; }
/* Author: wraps onto new lines, but NO MORE than two — the tail is cut off
   with an ellipsis (line-clamp, like the cover caption .lib-cap). */
.lib-meta-author { font-size: .92rem; color: var(--ui-fg); overflow-wrap: break-word;
    display: -webkit-box; -webkit-line-clamp: 2; -webkit-box-orient: vertical; overflow: hidden; }
.lib-meta-date { font-size: .85rem; color: var(--ui-muted); font-variant-numeric: tabular-nums;
    margin-top: auto; padding-top: .15rem; }
/* Caption — a plate over the bottom of the cover, does not overlap the shelf. */
.lib-cap { position: absolute; left: 0; right: 0; bottom: 0; padding: .4rem .45rem;
    background: linear-gradient(transparent, rgba(0, 0, 0, .5) 32%, rgba(0, 0, 0, .82));
    color: #fff; font-size: .76rem; line-height: 1.22; border-radius: 0 0 2px 2px;
    display: -webkit-box; -webkit-line-clamp: 3; -webkit-box-orient: vertical; overflow: hidden; }
/* Series volume-number badge: a circle sits centered on the top-left corner of the cover
   (sticking outward). Self-contained — a dark fill + a golden stroke + a light
   number + a shadow — readable on both dark and light themes, and over any cover.
   Drawn ONLY when the book has a volume number (otherwise the element is absent entirely). */
.lib-badge { position: absolute; top: 0; left: 0; transform: translate(-50%, -50%); z-index: 3;
    min-width: 1.6rem; height: 1.6rem; padding: 0 .34rem; box-sizing: border-box;
    display: flex; align-items: center; justify-content: center; border-radius: 999px;
    background: #1c1814; color: #f4dca0; border: 2px solid #e0bd6e;
    font-size: .82rem; font-weight: 700; font-variant-numeric: tabular-nums;
    box-shadow: 0 2px 5px rgba(0, 0, 0, .55); }
.lib-open-hit { position: absolute; inset: 0; border: 0; padding: 0; margin: 0;
    background: transparent; z-index: 2; cursor: pointer; -webkit-tap-highlight-color: transparent; }
.lib-cover > .lib-badge { pointer-events: none; }
.lib-delete-hit { position: absolute; top: 0; right: 0; transform: translate(50%, -50%);
    width: 44px; height: 44px; padding: 0; margin: 0; border: 0; background: transparent;
    z-index: 4; cursor: pointer; display: none; align-items: center; justify-content: center;
    -webkit-tap-highlight-color: transparent; }
.lib-book[data-kavi-actions=true] .lib-delete-hit { display: flex; }
.lib-delete-hit .lib-delete-badge { position: static; transform: none; padding: 0;
    width: 1.6rem; min-width: 1.6rem; }
.lib-delete-hit:focus-visible, .lib-open-hit:focus-visible { outline: 2px solid var(--ui-fg); outline-offset: 3px; }
.lib-delete-dialog { width: min(34rem, 90vw); max-height: 88dvh; overflow: auto;
    padding: 1.4rem; border: 1px solid var(--sheet-border); border-radius: 1.2rem;
    background: var(--sheet-bg); color: var(--ui-fg); font-family: var(--ui-font);
    backdrop-filter: blur(22px); box-shadow: 0 18px 70px rgba(0, 0, 0, .4); }
.lib-delete-dialog::backdrop { background: var(--ui-shade); backdrop-filter: blur(4px); }
.lib-delete-dialog h2 { margin: 0 0 1rem; font-size: 1.25rem; }
.lib-delete-path { color: var(--ui-muted); font-size: .82rem; overflow-wrap: anywhere; }
.lib-delete-error { color: #d84436; }
.lib-delete-buttons { display: flex; justify-content: center; gap: .8rem; flex-wrap: wrap; }
.lib-delete-pending { position: fixed; z-index: 295; bottom: 1rem; left: 50%; transform: translateX(-50%); max-width: calc(100vw - 2rem); }
.lib-delete-pending button { background: var(--sheet-bg); color: var(--ui-fg); box-shadow: 0 2px 10px #0005; white-space: normal; }
.lib-delete-buttons button { font: inherit; min-height: 44px; padding: .55rem 1rem;
    border: 1px solid var(--ui-line); border-radius: .6rem; background: var(--card-bg); color: inherit; }
.lib-delete-buttons .lib-delete-confirm { background: #b92822; color: white; border-color: #b92822; }
.lib-delete-buttons button:disabled { opacity: .5; }
.lib-empty { grid-column: 1 / -1; padding: 2rem; color: var(--ui-muted); }

/* "Author" mode: a vertical list of sections — the author name, with their shelves below. */
.lib-authors { flex: 1; overflow-y: auto; overflow-x: hidden; padding: 1.2rem 1.2rem 2.5rem; }
.lib-author-name { font-size: 1.25rem; font-weight: 700; margin: 1.4rem 0 1rem; }
.lib-authors section:first-child .lib-author-name { margin-top: 0; }
/* Author shelf — the same grid as the general shelves, but the common container scrolls. */
.lib-shelf-row { display: grid; grid-template-columns: repeat(auto-fill, minmax(138px, 1fr));
    gap: 2.3rem 1.4rem; margin-bottom: 1.2rem; }
@media (min-width: 900px) {
    .lib-shelf-row { grid-template-columns: repeat(auto-fill, minmax(158px, 1fr)); gap: 2.6rem 1.6rem; }
}

/* Folders mode: the path, card-index drawers (wooden), below — the books of the current folder. */
.lib-folders { flex: 1; overflow-y: auto; overflow-x: hidden; padding: 1rem 1.2rem 2.5rem; }
.lib-path { display: flex; align-items: center; gap: .8rem; margin-bottom: 1rem; }
.lib-up { font: inherit; padding: .55rem 1rem; border: 1px solid var(--ui-line); border-radius: .6rem;
    background: transparent; color: var(--ui-fg); cursor: pointer; }
.lib-crumb { color: var(--ui-muted); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.lib-drawers { display: grid; grid-template-columns: repeat(auto-fill, minmax(150px, 1fr)); gap: 1rem; margin-bottom: 1.8rem; }
/* Dark wood texture: fine fibers + uneven veins + variations between boards. */
.lib-drawer { position: relative; aspect-ratio: 4 / 3; border: 0; cursor: pointer; padding: .6rem;
    display: flex; align-items: center; justify-content: center; border-radius: 5px;
    background-color: #3f2c19;
    background-image:
        repeating-linear-gradient(0deg, rgba(0, 0, 0, .17) 0 1px, transparent 1px 4px),
        repeating-linear-gradient(1.5deg, rgba(120, 82, 44, .16) 0 2px, transparent 2px 9px),
        repeating-linear-gradient(0deg, rgba(255, 235, 205, .05) 0 2px, transparent 2px 22px),
        linear-gradient(95deg, #573c22, #36240f);
    box-shadow: inset 0 0 0 2px rgba(0, 0, 0, .3), inset 0 2px 7px rgba(255, 220, 180, .1), 0 6px 11px rgba(0, 0, 0, .42); }
.lib-drawer-label { background: #f4ecd8; color: #2e2113; border: 1px solid #9c876a;
    margin-bottom: .6rem; padding: .35rem .7rem; font-size: calc(1.02rem - .5px); line-height: 1.2; font-weight: 600;
    border-radius: 3px; max-width: 92%; text-align: center; overflow-wrap: break-word; }
/* Keep padding outside the clamped text so partial extra lines cannot leak into it. */
.lib-drawer-label > span { overflow: hidden; display: -webkit-box; -webkit-line-clamp: 3; -webkit-box-orient: vertical; }
.lib-drawer-knob { position: absolute; bottom: 9px; left: 50%; transform: translateX(-50%);
    width: 15px; height: 15px; border-radius: 50%;
    background: radial-gradient(circle at 38% 32%, #f7e08a, #d4af37 45%, #8a6914 80%, #6e510e);
    box-shadow: 0 1px 2px rgba(0, 0, 0, .55), inset 0 -1px 2px rgba(0, 0, 0, .35); }
/* Desktop: books and drawers are larger. */
@media (min-width: 900px) {
    .lib-shelves { grid-template-columns: repeat(auto-fill, minmax(158px, 1fr)); gap: 2.6rem 1.6rem; }
    .lib-drawers { grid-template-columns: repeat(auto-fill, minmax(170px, 1fr)); }
}

"#
    };
}

pub(super) use css;
