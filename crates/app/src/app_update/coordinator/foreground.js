(() => {
    let last = null;
    function update() {
        let active = false;
        try {
            active = !document.hidden && window.KaviUiRotation?.isActive?.() === true;
        } catch (_) {
            active = false;
        }
        if (active !== last) {
            last = active;
            dioxus.send(active);
        }
    }
    function hide() {
        if (last !== false) {
            last = false;
            dioxus.send(false);
        }
    }
    function manual() { dioxus.send({kind: 'manual'}); }
    function later(event) {
        const tag = event.detail?.tag;
        if (typeof tag === 'string' && tag.length <= 64) {
            dioxus.send({kind: 'later', tag});
        }
    }
    document.addEventListener('visibilitychange', update);
    window.addEventListener('kavi:window-state', update);
    window.addEventListener('focus', update);
    window.addEventListener('blur', hide);
    window.addEventListener('pageshow', update);
    window.addEventListener('pagehide', hide);
    window.addEventListener('kavi:update-check', manual);
    window.addEventListener('kavi:update-later', later);
    update();
})();
