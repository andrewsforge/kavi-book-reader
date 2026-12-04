(() => {
    const root = document.querySelector(`[data-welcome-owner="${welcomeOwner}"]`);
    const modalEpoch = () => window.__kaviActiveModal?.epoch || 0;
    const send = (value, epoch = modalEpoch()) => { try { dioxus.send({resume: value, epoch}); } catch (_) {} };
    if (!root) { send(false); return; }
    const layer = root.querySelector('.welcome-artwork');
    const plane = root.querySelector('.welcome-gesture');
    const underlay = root.querySelector('.welcome-underlay');
    const reduced = window.matchMedia('(prefers-reduced-motion: reduce)');
    const pointers = new Set();
    let active = null, spring = null, consumed = false, disposed = false;
    let offset = 0;
    const initial = root.getBoundingClientRect();
    let width = initial.width, height = initial.height;
    const disabled = () => !!window.__kaviActiveModal?.blocked
        || root.dataset.gestureDisabled === 'true' || !root.isConnected;
    const paint = value => {
        offset = value;
        layer.style.transform = `translateY(${-value}px)`;
    };

    // The release click may arrive after welcome unmounts; the next input removes this guard.
    function suppressClick() {
        function cleanup() {
            window.removeEventListener('click', click, true);
            window.removeEventListener('pointerdown', cleanup, true);
            window.removeEventListener('kavi:modal-state', cleanup);
        }
        function click(event) {
            if (window.__kaviActiveModal?.blocked) { cleanup(); return; }
            event.preventDefault(); event.stopImmediatePropagation(); cleanup();
        }
        window.addEventListener('click', click, true);
        window.addEventListener('pointerdown', cleanup, true);
        window.addEventListener('kavi:modal-state', cleanup);
    }
    function releaseCapture(id) {
        try { if (plane.hasPointerCapture(id)) plane.releasePointerCapture(id); } catch (_) {}
    }
    function returnHome() {
        if (spring) return;
        const start = offset;
        paint(0);
        if (!start || disposed) return;
        const frames = reduced.matches
            ? [{ transform: `translateY(${-start}px)` }, { transform: 'translateY(0)' }]
            : [{ transform: `translateY(${-start}px)` },
                { transform: `translateY(${start * 0.05}px)`, offset: 0.72 },
                { transform: 'translateY(0)' }];
        spring = layer.animate(frames, {
            duration: reduced.matches ? 120 : 400,
            easing: 'cubic-bezier(.2,.7,.3,1)',
        });
        const current = spring;
        current.finished.then(() => { if (spring === current) spring = null; }).catch(() => {});
    }
    function cancel() {
        const previous = active;
        active = null;
        if (previous) releaseCapture(previous.id);
        returnHome();
    }
    function down(event) {
        pointers.add(event.pointerId);
        if (pointers.size > 1) { cancel(); return; }
        consumed = false;
        if (event.target !== plane || disabled() || spring || !event.isPrimary
            || (event.pointerType === 'mouse' && event.button !== 0)
            || !underlay.complete || !underlay.naturalWidth) return;
        const bottom = root.getBoundingClientRect().bottom;
        const tops = [...layer.querySelectorAll('.welcome-glass-icon')]
            .map(icon => icon.getBoundingClientRect().top);
        const threshold = bottom - Math.min(...tops);
        if (!(threshold > 0)) return;
        active = { id: event.pointerId, x: event.clientX, y: event.clientY, threshold, epoch: modalEpoch() };
        try { plane.setPointerCapture(event.pointerId); } catch (_) { cancel(); }
    }
    function move(event) {
        if (!active || active.id !== event.pointerId) return;
        if (disabled() || active.epoch !== modalEpoch()) { cancel(); return; }
        const up = active.y - event.clientY;
        const dx = Math.abs(event.clientX - active.x);
        const travel = up > dx * 1.25 ? up : 0;
        consumed ||= Math.hypot(dx, up) > 4;
        paint(travel);
        if (consumed) event.preventDefault();
    }
    function up(event) {
        if (!pointers.delete(event.pointerId)) return;
        if (!active || active.id !== event.pointerId) {
            if (!pointers.size && consumed) suppressClick();
            return;
        }
        move(event);
        const previous = active;
        const resume = previous && !disabled() && !pointers.size && offset > previous.threshold;
        active = null;
        releaseCapture(event.pointerId);
        returnHome();
        if (consumed) suppressClick();
        if (resume) send(true, previous.epoch);
    }
    function interrupted(event) {
        if (!pointers.delete(event.pointerId)) return;
        if (active && active.id === event.pointerId) cancel();
        if (!pointers.size && consumed) suppressClick();
    }
    function lostCapture(event) {
        if (active && active.id === event.pointerId) interrupted(event);
    }
    function otherPointer(event) {
        if (active && event.pointerId !== active.id) {
            pointers.add(event.pointerId);
            cancel();
        }
    }
    function blur() { pointers.clear(); cancel(); }
    function visibility() { if (document.hidden) blur(); }
    function modalChanged() {
        const previous = active;
        active = null; pointers.clear(); consumed = false;
        if (previous) releaseCapture(previous.id);
        if (spring) { const previousSpring = spring; spring = null; previousSpring.cancel(); }
        paint(0);
    }
    const mutations = new MutationObserver(() => { if (active && disabled()) cancel(); });
    mutations.observe(root, { attributes: true, attributeFilter: ['data-gesture-disabled'] });
    const resize = new ResizeObserver(() => {
        const bounds = root.getBoundingClientRect();
        if (bounds.width !== width || bounds.height !== height) {
            width = bounds.width; height = bounds.height;
            cancel();
        }
    });
    resize.observe(root);
    function detach(event) {
        if (event.detail !== welcomeOwner) return;
        disposed = true;
        cancel();
        if (spring) spring.cancel();
        paint(0);
        mutations.disconnect(); resize.disconnect();
        root.removeEventListener('pointerdown', down, true);
        root.removeEventListener('pointermove', move, true);
        window.removeEventListener('pointerup', up, true);
        window.removeEventListener('pointercancel', interrupted, true);
        window.removeEventListener('pointerdown', otherPointer, true);
        window.removeEventListener('blur', blur);
        window.removeEventListener('kavi:modal-state', modalChanged);
        document.removeEventListener('visibilitychange', visibility);
        root.removeEventListener('lostpointercapture', lostCapture, true);
        window.removeEventListener('kavi:welcome-detach', detach);
        send(false);
    }
    root.addEventListener('pointerdown', down, true);
    root.addEventListener('pointermove', move, true);
    window.addEventListener('pointerup', up, true);
    window.addEventListener('pointercancel', interrupted, true);
    window.addEventListener('pointerdown', otherPointer, true);
    window.addEventListener('blur', blur);
    window.addEventListener('kavi:modal-state', modalChanged);
    document.addEventListener('visibilitychange', visibility);
    root.addEventListener('lostpointercapture', lostCapture, true);
    window.addEventListener('kavi:welcome-detach', detach);
})();
