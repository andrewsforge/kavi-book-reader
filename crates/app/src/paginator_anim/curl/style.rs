//! Stylesheet of the CSS 3D page-curl overlay.

/// CSS for the live-DOM CSS 3D curl overlay.
pub const CURL_CSS: &str = r"
.kavi-flip-stage {
    position: fixed; overflow: visible; pointer-events: none; z-index: 4;
    color: var(--kavi-flip-fg, var(--content-fg));
    background-color: var(--kavi-flip-bg, var(--content-bg));
    --kavi-curl-progress: 0; --kavi-curl-shadow-opacity: 0;
    --kavi-curl-gloss-opacity: 0; --kavi-curl-back-opacity: 0;
}
.kavi-flip-spread {
    position: absolute; inset: 0; overflow: visible;
}
.kavi-flip-next { z-index: 0; }
.kavi-flip-current { z-index: 1; }
.kavi-flip-half, .kavi-flip-face {
    position: absolute; overflow: hidden; color: var(--kavi-flip-fg, var(--content-fg));
    background-color: var(--kavi-flip-bg, var(--content-bg));
    background-image: var(--kavi-flip-bg-img, none);
    background-repeat: no-repeat;
}
.kavi-flip-one .kavi-flip-half, .kavi-flip-one .kavi-flip-face {
    background-size: cover; background-position: center;
}
.kavi-flip-two .kavi-flip-half, .kavi-flip-two .kavi-flip-face {
    background-size: 100% 100%; background-position: center;
}
.kavi-flip-half { top: 0; }
.kavi-flip-face {
    inset: 0; transform-style: preserve-3d;
    backface-visibility: hidden; -webkit-backface-visibility: hidden;
}
.kavi-flip-page-slot {
    position: absolute; overflow: visible;
}
.kavi-flip-page-slot > .kavi-col {
    width: 100% !important; height: 100% !important; max-width: none !important;
    background: transparent;
}
.kavi-flip-leaf-perspective {
    position: absolute; overflow: visible; z-index: 2; perspective: 1800px;
}
.kavi-flip-leaf {
    position: absolute; inset: 0; transform-style: preserve-3d; will-change: transform;
}
.kavi-flip-back { transform: rotateY(180deg); }
.kavi-curl-face-gloss, .kavi-curl-face-shade, .kavi-curl-spine-shadow, .kavi-curl-leaf-shadow {
    position: absolute; pointer-events: none;
}
.kavi-curl-face-gloss {
    inset: 0; opacity: var(--kavi-curl-gloss-opacity);
    background: linear-gradient(105deg, rgba(255,255,255,0) 30%, rgba(255,255,255,.28) 49%, rgba(255,255,255,0) 68%);
    mix-blend-mode: screen;
}
.kavi-curl-face-shade {
    inset: 0; opacity: var(--kavi-curl-back-opacity);
    background: linear-gradient(90deg, rgba(0,0,0,.22), rgba(0,0,0,.04) 45%, rgba(0,0,0,.18));
}
.kavi-curl-spine-shadow {
    top: 0; bottom: 0; width: 64px; opacity: var(--kavi-curl-shadow-opacity); z-index: 5;
}
.kavi-curl-next .kavi-curl-spine-shadow {
    background: linear-gradient(90deg, rgba(0,0,0,.36), rgba(0,0,0,0));
}
.kavi-curl-prev .kavi-curl-spine-shadow {
    background: linear-gradient(270deg, rgba(0,0,0,.36), rgba(0,0,0,0));
}
.kavi-curl-leaf-shadow {
    opacity: var(--kavi-curl-shadow-opacity); z-index: 1; filter: blur(10px);
    background: linear-gradient(90deg, rgba(0,0,0,.24), rgba(0,0,0,.03));
    transform: translateZ(-1px);
}
.kavi-curl-prev .kavi-curl-leaf-shadow {
    background: linear-gradient(270deg, rgba(0,0,0,.24), rgba(0,0,0,.03));
}
";
