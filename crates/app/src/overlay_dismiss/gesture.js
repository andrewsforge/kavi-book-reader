(() => {
    const grip = document.querySelector(`[data-overlay-owner="${overlayOwner}"]`);
    const panel = grip?.closest(overlayKind === 'settings' ? '.settings-sheet' : '.library');
    if (!panel) { dioxus.send({close: false, epoch: window.__kaviActiveModal?.epoch || 0}); return; }
    const reduced = matchMedia('(prefers-reduced-motion: reduce)');
    const initialTranslate = panel.style.translate;
    let contact = null, animation = null, disposed = false, closing = false, committed = false, offset = 0;
    let width = panel.clientWidth, height = panel.clientHeight;
    const alive = () => !disposed && panel.isConnected && grip.isConnected;
    const foreground = () => !document.hidden
        && (!window.KaviUiRotation?.isActive || window.KaviUiRotation.isActive());
    const modalEpoch = () => window.__kaviActiveModal?.epoch || 0;
    function covered() {
        return !!window.__kaviActiveModal?.blocked || !!document.querySelector('.picker-shade')
            || (overlayKind === 'settings' && !!document.querySelector('.library'));
    }
    function send(value, epoch = modalEpoch()) {
        try { dioxus.send({close: value, epoch}); return true; }
        catch (error) {
            if (!disposed) console.warn('Overlay close channel unavailable', error);
            return false;
        }
    }
    function paint(value) {
        offset = value;
        // Individual translate composes with the existing centered-panel transform.
        panel.style.translate = `0 ${value}px`;
    }
    function restore() {
        offset = 0;
        if (initialTranslate) panel.style.translate = initialTranslate;
        else panel.style.removeProperty('translate');
        delete grip.dataset.dragging;
    }
    function stopAnimation() {
        const previous = animation;
        animation = null;
        if (previous) previous.cancel();
    }
    function release(id) {
        try { if (grip.hasPointerCapture(id)) grip.releasePointerCapture(id); }
        catch (_) { /* Capture may already have been revoked by Android. */ }
    }
    // Only the consumed contact's compatibility click survives the panel unmount.
    // A fresh pointer or keyboard action removes this bounded guard first.
    function suppressClick(id) {
        function cleanup() {
            window.removeEventListener('click', click, true);
            window.removeEventListener('pointerdown', cleanup, true);
            window.removeEventListener('keydown', cleanup, true);
            window.removeEventListener('kavi:modal-state', cleanup);
        }
        function click(event) {
            if (window.__kaviActiveModal?.blocked) { cleanup(); return; }
            if (event.detail === 0 || (event.pointerId > 0 && event.pointerId !== id)) return;
            event.preventDefault(); event.stopImmediatePropagation(); cleanup();
        }
        window.addEventListener('click', click, true);
        window.addEventListener('pointerdown', cleanup, true);
        window.addEventListener('keydown', cleanup, true);
        window.addEventListener('kavi:modal-state', cleanup);
    }
    function close(travel, epoch) {
        if (!alive() || !foreground() || covered() || epoch !== modalEpoch()) {
            closing = false; restore();
            /* observe:cancelled */
            return;
        }
        closing = false; committed = true;
        if (!send(true, epoch)) { committed = false; restore(); return; }
        dioxus.recv().then(accepted => {
            if (!alive()) return;
            if (accepted === true) {
                /* observe:committed */
            } else {
                committed = false; restore();
                /* observe:cancelled */
            }
        }).catch(() => { if (alive()) { committed = false; restore(); } });
    }
    function settle(target, commit, travel, epoch) {
        const start = offset;
        stopAnimation();
        closing = commit;
        delete grip.dataset.dragging;
        if (reduced.matches || typeof panel.animate !== 'function') {
            if (commit) { paint(target); close(travel, epoch); } else restore();
            return;
        }
        paint(target);
        const current = panel.animate(
            [{ translate: `0 ${start}px` }, { translate: `0 ${target}px` }],
            { duration: commit ? 180 : 160, easing: 'cubic-bezier(.2,.7,.3,1)' }
        );
        animation = current;
        current.finished.then(() => {
            if (animation !== current || !alive()) return;
            animation = null;
            if (commit) close(travel, epoch); else restore();
        }).catch(() => { /* Cancellation owns cleanup and never closes the panel. */ });
    }
    function cancel(reason) {
        const previous = contact, pending = closing;
        const travel = offset;
        contact = null; closing = false;
        stopAnimation(); restore();
        if (previous) {
            release(previous.id);
            if (previous.locked) suppressClick(previous.id);
        }
        if (previous || pending) {
            /* observe:cancel */
        }
    }
    function down(event) {
        if (contact || animation || closing || committed || !alive() || !foreground() || covered()
            || !event.isPrimary || (event.pointerType === 'mouse' && event.button !== 0)) return;
        const bounds = panel.getBoundingClientRect();
        contact = { id: event.pointerId, x: event.clientX, y: event.clientY, locked: false, epoch: modalEpoch(),
            threshold: Math.min(96, Math.max(48, bounds.height * .15)),
            exit: Math.max(0, innerHeight - bounds.top) + 1 };
        try { grip.setPointerCapture(event.pointerId); }
        catch (_) { cancel('capture'); return; }
        event.preventDefault();
    }
    function move(event) {
        const current = contact;
        if (!current || current.id !== event.pointerId) return;
        if (covered() || current.epoch !== modalEpoch()) { cancel('modal'); return; }
        const dx = event.clientX - current.x, dy = event.clientY - current.y;
        if (!current.locked) {
            if (Math.hypot(dx, dy) < 8) return;
            if (dy <= 1.25 * Math.abs(dx)) { cancel('direction'); return; }
            current.locked = true; grip.dataset.dragging = 'true';
        }
        paint(Math.max(0, dy));
        event.preventDefault();
    }
    function up(event) {
        if (!contact || contact.id !== event.pointerId) return;
        move(event);
        const current = contact;
        if (!current) return;
        const travel = offset;
        contact = null;
        release(current.id);
        if (current.locked) { suppressClick(current.id); event.preventDefault(); }
        if (!alive() || !foreground() || covered()) {
            restore();
            /* observe:cancelled */
            return;
        }
        if (current.locked && travel >= current.threshold) {
            settle(Math.max(current.exit, travel), true, travel, current.epoch);
        } else {
            /* observe:released */
            if (current.locked) settle(0, false, travel, current.epoch); else restore();
        }
    }
    function otherPointer(event) {
        if (contact && event.pointerId !== contact.id) cancel('multitouch');
    }
    function interrupted(event) {
        if (contact && contact.id === event.pointerId) cancel('cancelled');
    }
    function resized() { cancel('resize'); }
    function blur() { cancel('hidden'); }
    function visibility() { if (!foreground()) cancel('hidden'); }
    function motionChanged() { cancel('motion'); }
    function modalChanged() { cancel('modal'); }
    const resize = new ResizeObserver(() => {
        if (width !== panel.clientWidth || height !== panel.clientHeight) {
            width = panel.clientWidth; height = panel.clientHeight; resized();
        }
    });
    function detach(event) {
        if (event.detail !== overlayOwner) return;
        cancel('unmounted'); disposed = true;
        resize.disconnect();
        grip.removeEventListener('pointerdown', down);
        grip.removeEventListener('pointermove', move);
        grip.removeEventListener('pointerup', up);
        grip.removeEventListener('pointercancel', interrupted);
        grip.removeEventListener('lostpointercapture', interrupted);
        window.removeEventListener('pointerdown', otherPointer, true);
        window.removeEventListener('resize', resized);
        window.removeEventListener('blur', blur);
        window.removeEventListener('kavi:window-state', visibility);
        window.removeEventListener('kavi:modal-state', modalChanged);
        window.removeEventListener('kavi:overlay-detach', detach);
        document.removeEventListener('visibilitychange', visibility);
        reduced.removeEventListener('change', motionChanged);
        send(false);
    }
    grip.addEventListener('pointerdown', down);
    grip.addEventListener('pointermove', move);
    grip.addEventListener('pointerup', up);
    grip.addEventListener('pointercancel', interrupted);
    grip.addEventListener('lostpointercapture', interrupted);
    window.addEventListener('pointerdown', otherPointer, true);
    window.addEventListener('resize', resized);
    window.addEventListener('blur', blur);
    window.addEventListener('kavi:window-state', visibility);
    window.addEventListener('kavi:modal-state', modalChanged);
    window.addEventListener('kavi:overlay-detach', detach);
    document.addEventListener('visibilitychange', visibility);
    reduced.addEventListener('change', motionChanged);
    resize.observe(panel);
})();
