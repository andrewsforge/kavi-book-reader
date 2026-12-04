const held = () => !document.hidden && window.KaviUiRotation?.isActive?.() === true
    && window.__kaviActiveModal?.blocked && window.__kaviActiveModal.epoch === request.epoch;
if (!held()) {
    await new Promise(resolve => {
        let timer;
        const finish = () => {
            window.removeEventListener('kavi:modal-state', ready);
            clearTimeout(timer);
            resolve();
        };
        const ready = () => {
            if (held() || (window.__kaviActiveModal?.epoch ?? 0) > request.epoch) finish();
        };
        window.addEventListener('kavi:modal-state', ready);
        timer = setTimeout(finish, 450);
    });
}
function snapshot() {
    // An already accepted turn can outlive the modal transition until the reader acknowledges it.
    if (!held() || window.__kaviTurnState?.request) return null;
    if (request.kind === 'welcome') {
        return document.querySelector('.reader.welcome-screen') && !document.getElementById('kavi-pages')
            ? {kind: 'welcome'} : null;
    }
    const reader = document.querySelector('.reader:not(.welcome-screen)');
    if (!reader) return null;
    if (request.kind === 'fixed') {
        const pages = reader.querySelector('#kavi-pages[data-kavi-content=fixed]');
        const pdf = window.__kaviPdfBridge;
        const img = pages?.querySelector('.kavi-pdf-col img');
        if (!img?.complete || !img.naturalWidth || !pdf?.checkpointSettled?.()
            || !Number.isSafeInteger(pdf.currentPage) || pdf.currentPage < 1
            || !Number.isSafeInteger(pdf.documentSeq) || pdf.documentSeq < 1) return null;
        return {kind: 'fixed', page: pdf.currentPage, generation: pdf.documentSeq};
    }
    if (reader.classList.contains('scroll')) {
        const body = reader.querySelector('.viewport .page');
        if (body?.firstChild?.nodeValue !== 'kavi-source:' + request.source
            || !Number.isFinite(window.scrollY) || window.scrollY < 0) return null;
        return {kind: 'scroll', offset: window.scrollY};
    }
    const page = window.__kaviPag?.currentPages?.();
    if (!page || page.source !== 'kavi-source:' + request.source || page.layout_waiting
        || !Number.isSafeInteger(page.left) || page.left < 1
        || typeof page.sig !== 'string' || !page.sig.length || page.sig.length > 1024
        || (page.anchor != null && (typeof page.anchor !== 'string' || page.anchor.length > 4096))) return null;
    return {kind: 'page', page: page.left, anchor: page.anchor || null, signature: page.sig};
}
const first = snapshot();
if (!first) return null;
await new Promise(resolve => requestAnimationFrame(resolve));
const second = snapshot();
return JSON.stringify(first) === JSON.stringify(second) ? second : null;
