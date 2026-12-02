//! Welcome artwork, status layout and silhouette-shaped glass controls.

macro_rules! css {
    () => {
        r"
.welcome[data-welcome-active=false] { display: none; position: fixed; z-index: 99; }
.reader > #kavi-pages[data-kavi-header-ready=false] ~ .welcome,
.reader > #kavi-pages[data-kavi-opening] ~ .welcome,
.reader > #kavi-pages:empty ~ .welcome,
.reader > #kavi-pages[data-kavi-content=fixed]:not(:has(.kavi-pdf-img)) ~ .welcome,
.welcome[data-welcome-active=false]:has(> #kavi-warm[data-visible=true]) { display: flex; }
.welcome[data-welcome-active=false] .welcome-control { display: none; }
.welcome-readiness { position: relative; z-index: 3; margin: auto 0; }
.welcome[data-welcome-active=true] > .welcome-readiness,
.welcome:has(> #kavi-warm[data-visible=true]) > .welcome-readiness { display: none; }
.welcome[data-welcome-active=true] > #kavi-warm { display: none !important; }
.welcome { position: absolute; inset: 0; z-index: 6; overflow: hidden; isolation: isolate;
    display: flex; flex-direction: column; align-items: center; justify-content: space-between;
    box-sizing: border-box; padding: 2.4rem 1.5rem; text-align: center; background: #000; }
.welcome-underlay { position: absolute; inset: 0; z-index: 0; width: 100%; height: 100%;
    object-fit: cover; pointer-events: none; user-select: none; }
.welcome-artwork { position: absolute; inset: 0; z-index: 2; padding: 2.4rem 1.5rem;
    background: #000 var(--wbg-land) center/cover no-repeat; pointer-events: none;
    transform: translateY(0); }
@media (orientation: portrait) { .welcome-artwork { background-image: var(--wbg-port); } }
.welcome-media { position: absolute; inset: 0; width: 100%; height: 100%;
    object-fit: cover; object-position: var(--welcome-media-position, 70% 35%);
    pointer-events: none; user-select: none; -webkit-user-select: none; }
.welcome-video { opacity: 0; }
.welcome[data-video-ready=true] .welcome-video { opacity: 1; }
@media (prefers-reduced-motion: reduce) { .welcome-video { display: none; } }
.welcome-gesture { position: absolute; inset: 0; z-index: 1; touch-action: none; user-select: none; -webkit-user-select: none; }
.welcome-center, .welcome-error { position: relative; z-index: 3; }
.welcome-title { position: absolute; z-index: 1; top: 0; left: 0; right: 0;
    width: min(30rem, calc(100% - 3rem)); aspect-ratio: 3 / 1; margin-inline: auto;
    pointer-events: none; user-select: none; -webkit-user-select: none;
    filter: drop-shadow(0 2px 4px rgba(0,0,0,.65)); }
/* The original PNG includes transparent padding; keep its proportions unchanged. */
.welcome-title::before { content: ''; position: absolute; inset: 0;
    background: linear-gradient(180deg, #ff791b 28%, #ff942d 48%, #ffb34d 69%);
    -webkit-mask: url('/kavi-bg/welcome-banner') center / contain no-repeat;
    mask: url('/kavi-bg/welcome-banner') center / contain no-repeat; }
.welcome-center { display: flex; flex-direction: column; align-items: center; gap: 1rem; margin: auto 0;
    background: rgba(0,0,0,.5); padding: 1.6rem 2rem; border-radius: 16px; }
.welcome-error { display: flex; flex-direction: column; align-items: center; gap: .6rem;
    margin-top: auto; margin-bottom: calc(76px + env(safe-area-inset-bottom,0px)); padding: 1rem 1.4rem;
    max-width: min(38rem,100%); max-height: calc(100% - 150px); overflow-y: auto; touch-action: pan-y;
    box-sizing: border-box; border-radius: 14px; background: rgba(0,0,0,.65); }
.welcome-spinner { width: 72px; height: 72px; border-radius: 50%;
    background: conic-gradient(from 0deg,rgba(224,189,110,.08),#e0bd6e);
    -webkit-mask: radial-gradient(farthest-side,transparent calc(100% - 7px),#000 0);
    mask: radial-gradient(farthest-side,transparent calc(100% - 7px),#000 0); animation: kavi-spin .9s linear infinite; }
.welcome-load-label { color: #fff; font-size: 1.2rem; font-weight: 600; }
.welcome-load-book { color: #f4dca0; font-size: 1.02rem; max-width: 80vw; line-height: 1.35;
    text-shadow: 0 1px 3px rgba(0,0,0,.6); }
.welcome-err-icon { font-size: 3rem; line-height: 1; color: #e0bd6e;
    filter: drop-shadow(0 2px 4px rgba(0,0,0,.5)); }
.welcome-ok { margin-top: .4rem; padding: .5rem 2.4rem; border: none;
    border-radius: 8px; background: #e0bd6e; color: #1c1814; font-size: 1rem; font-weight: 700; cursor: pointer; }
.welcome-ok:hover { background: #f0d090; }
.welcome-resume-help { color: #f4dca0; font: 1rem/1.4 var(--ui-font); }
.welcome-error-link { color: inherit; font: inherit; border: 0; padding: 0; background: none;
    text-decoration: underline; text-underline-offset: .2em; cursor: pointer; }
.welcome-control { position: absolute; bottom: calc(16px + env(safe-area-inset-bottom,0px));
    width: 76px; height: 76px; padding: 8px; margin: 0; border: 0; background: transparent;
    display: grid; place-items: center; cursor: pointer; pointer-events: auto; -webkit-tap-highlight-color: transparent; }
.welcome-settings { left: calc(16px + env(safe-area-inset-left,0px)); }
.welcome-library { right: calc(16px + env(safe-area-inset-right,0px)); }
.welcome-control:focus-visible { outline: 2px solid rgba(255,255,255,.85); outline-offset: 2px; border-radius: 12px; }
.welcome-control:disabled { pointer-events: none; }
.welcome-glass-icon { display: block; position: relative; width: 60px; height: 60px;
    transition: transform .12s ease; pointer-events: none; }
.welcome-control:active .welcome-glass-icon { transform: scale(.94); }
.welcome-glass-fill { position: absolute; inset: 0;
    -webkit-backdrop-filter: blur(4px) saturate(115%); backdrop-filter: blur(4px) saturate(115%);
    background: linear-gradient(145deg,rgba(255,255,255,.2),rgba(232,242,255,.035) 45%,rgba(255,255,255,.12));
    -webkit-mask-image: var(--welcome-mask); mask-image: var(--welcome-mask);
    -webkit-mask-size: 100% 100%; mask-size: 100% 100%;
    -webkit-mask-repeat: no-repeat; mask-repeat: no-repeat; }
.welcome-glass-edge { position: absolute; inset: 0; width: 100%; height: 100%;
    filter: drop-shadow(0 1px 1px rgba(0,0,0,.4)); }
@media (max-width: 480px) {
    .welcome-control { width: 64px; height: 64px; padding: 6px; }
    .welcome-glass-icon { width: 52px; height: 52px; }
    .welcome-settings { left: calc(10px + env(safe-area-inset-left,0px)); }
    .welcome-library { right: calc(10px + env(safe-area-inset-right,0px)); }
}
@media (prefers-reduced-motion: reduce) { .welcome-glass-icon { transition: none; } }
"
    };
}

pub(super) use css;
