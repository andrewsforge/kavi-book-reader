//! Overlay controls and layout-neutral match backgrounds.

macro_rules! css {
    () => {
        r"
::highlight(kavi-book-search) { background-color: rgba(144,238,144,.5); }
.book-search-ui { position: fixed; z-index: 60; box-sizing: border-box;
    padding: .4rem; border: 1px solid rgba(150,150,150,.3); border-radius: 14px;
    background: rgba(255,255,255,.3); color: var(--ui-fg);
    font: 1rem/1.35 var(--ui-font); box-shadow: 0 .35rem 1rem rgba(0,0,0,.15);
    backdrop-filter: blur(12px); -webkit-backdrop-filter: blur(12px); }
.reader.ui-dark .book-search-ui { background: rgba(35,35,35,.3); }
.book-search-ui form { display: flex; flex-wrap: wrap; align-items: center; gap: .35rem; }
.book-search-ui [hidden] { display: none !important; }
.book-search-ui input { flex: 1 1 12rem; min-width: 0; padding: .55rem .7rem;
    font: inherit; color: var(--ui-fg); background: var(--card-bg);
    border: 1px solid var(--ui-line); border-radius: 9px; }
.book-search-ui button { min-height: 44px; min-width: 44px; padding: .4rem .6rem;
    font: inherit; color: inherit; background: transparent; cursor: pointer;
    border: 0; border-radius: 9px; }
.book-search-ui button:focus-visible, .book-search-ui input:focus-visible { outline: 2px solid var(--ui-fg); outline-offset: 1px; }
.book-search-ui button:active { background: var(--seg-track); }
.book-search-ui button:disabled { opacity: .4; cursor: default; }
.book-search-toggle { display: flex; border-radius: 9px; background: var(--seg-track); }
.book-search-toggle button[aria-pressed=true] { background: var(--seg-thumb); box-shadow: 0 1px 3px rgba(0,0,0,.12); }
.book-search-directions { display: flex; justify-content: center; gap: .2rem; }
.book-search-directions button { width: 48px; height: 48px; padding: 7px; }
.book-search-directions svg { width: 100%; height: 100%; fill: currentColor; display: block; }
.book-search-status { max-width: 11rem; font-size: .85rem; text-align: center; }
.book-search-status:empty { display: none; }
.book-search-entry { width: min(42rem,94vw); }
.book-search-measure { position: absolute; left: -20000px; top: 0; height: 0; overflow: hidden; visibility: hidden; pointer-events: none; }
"
    };
}

pub(super) use css;
