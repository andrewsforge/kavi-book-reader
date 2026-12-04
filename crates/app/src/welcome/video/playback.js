(() => {
    const root = document.querySelector(`[data-welcome-owner="${welcomeOwner}"]`);
    const video = root?.querySelector('.welcome-video');
    const poster = root?.querySelector('.welcome-poster');
    const layer = root?.querySelector('.welcome-artwork');
    if (!video || !poster || !layer) return;
    const reduced = window.matchMedia('(prefers-reduced-motion: reduce)');
    let disposed = false, failed = false, starting = false, focused = true, playRequest = 0;

    function allowed() {
        return !disposed && !failed && focused && root.isConnected && !document.hidden
            && !window.__kaviActiveModal?.blocked
            && (!window.KaviUiRotation?.isActive || window.KaviUiRotation.isActive())
            && !reduced.matches && root.dataset.mediaBlocked !== 'true'
            && root.getClientRects().length > 0;
    }
    function fit() {
        if (disposed) return;
        const width = root.clientWidth, height = root.clientHeight;
        const sourceWidth = video.videoWidth || poster.naturalWidth || 1904;
        const sourceHeight = video.videoHeight || poster.naturalHeight || 1072;
        if (!width || !height) return;
        const scale = Math.max(width / sourceWidth, height / sourceHeight);
        const drawnWidth = sourceWidth * scale, drawnHeight = sourceHeight * scale;
        // Keep the rishi's face centered horizontally and above the viewport middle.
        // Clamp to the image edges so every aspect ratio remains fully covered.
        const x = Math.max(width - drawnWidth, Math.min(0, width * .5 - drawnWidth * .625));
        const y = Math.max(height - drawnHeight, Math.min(0, height * .4 - drawnHeight * .33));
        layer.style.setProperty('--welcome-media-position', `${x}px ${y}px`);
    }
    function update() {
        if (!allowed()) {
            playRequest += 1;
            starting = false;
            if (!video.paused) {
                video.pause();
                /* observe:paused */
            }
            if (reduced.matches) delete root.dataset.videoReady;
            // Hidden or covered media needs no stream or decoder. Keep only the
            // DOM node; the next visible surface starts its local stream once.
            if ((!root.getClientRects().length || root.dataset.mediaBlocked === 'true' || window.__kaviActiveModal?.blocked)
                && video.hasAttribute('src')) {
                video.removeAttribute('src');
                video.load();
                failed = false;
                delete root.dataset.videoReady;
                /* observe:released */
            }
            return;
        }
        if (starting || !video.paused) return;
        video.muted = true;
        if (!video.hasAttribute('src')) video.src = video.dataset.source;
        starting = true;
        const request = ++playRequest;
        video.play().then(() => {
            if (request !== playRequest) return;
            starting = false;
            if (!allowed()) video.pause();
        }).catch(error => {
            if (request !== playRequest) return;
            starting = false;
            if (disposed || error.name === 'AbortError') return;
            delete root.dataset.videoReady;
            // A blocked autoplay can be retried by the next real interaction.
            if (error.name !== 'NotAllowedError') fail();
        });
    }
    function playing() {
        if (!allowed()) { video.pause(); return; }
        root.dataset.videoReady = 'true';
        /* observe:playing */
    }
    function fail() {
        failed = true;
        video.pause();
        delete root.dataset.videoReady;
        /* observe:fallback */
        console.warn('Welcome video unavailable; retaining the still artwork');
    }
    function blur() { focused = false; update(); }
    function focus() { focused = true; update(); }
    const resize = new ResizeObserver(() => { fit(); update(); });
    const state = new MutationObserver(update);
    function detach(event) {
        if (event.detail !== welcomeOwner) return;
        disposed = true;
        resize.disconnect(); state.disconnect();
        document.removeEventListener('visibilitychange', update);
        window.removeEventListener('blur', blur);
        window.removeEventListener('focus', focus);
        window.removeEventListener('pagehide', blur);
        window.removeEventListener('pageshow', focus);
        window.removeEventListener('kavi:cover', update);
        window.removeEventListener('kavi:window-state', update);
        window.removeEventListener('kavi:modal-state', update);
        window.removeEventListener('kavi:welcome-detach', detach);
        root.removeEventListener('pointerup', update);
        reduced.removeEventListener('change', update);
        poster.removeEventListener('load', fit);
        video.removeEventListener('loadedmetadata', fit);
        video.removeEventListener('playing', playing);
        video.removeEventListener('error', fail);
        video.pause();
        video.removeAttribute('src');
        video.load();
        /* observe:detached */
    }
    resize.observe(root);
    state.observe(root, { attributes: true, attributeFilter: ['data-welcome-active', 'data-media-blocked'] });
    document.addEventListener('visibilitychange', update);
    window.addEventListener('blur', blur);
    window.addEventListener('focus', focus);
    window.addEventListener('pagehide', blur);
    window.addEventListener('pageshow', focus);
    window.addEventListener('kavi:cover', update);
    window.addEventListener('kavi:window-state', update);
    window.addEventListener('kavi:modal-state', update);
    window.addEventListener('kavi:welcome-detach', detach);
    root.addEventListener('pointerup', update);
    reduced.addEventListener('change', update);
    poster.addEventListener('load', fit);
    video.addEventListener('loadedmetadata', fit);
    video.addEventListener('playing', playing);
    video.addEventListener('error', fail);
    /* observe:attached */
    fit(); update();
})();
