(() => {
    if (window.__kaviActiveModal) return;
    let active = null, epoch = 0, waiting = false, returnFocus = null, returnScope = null;
    let nativeRequest = null, nativeAck = null, escapeHeld = false;
    let inputHeld = false, checkpointHeld = false, inertBody = null;

    function holdInput() {
        inputHeld = true;
        const body = document.body;
        if (body && 'inert' in body && !body.inert) {
            body.inert = true;
            inertBody = body;
        }
    }
    function releaseInput() {
        if (!inputHeld) return;
        inputHeld = false;
        if (inertBody) {
            inertBody.inert = false;
            inertBody = null;
        }
        if (!active) window.dispatchEvent(new Event('kavi:modal-state'));
    }

    function foreground() {
        if (document.hidden) return false;
        try {
            if (window.KaviUiRotation?.isActive) return window.KaviUiRotation.isActive() === true;
            return !window.KaviModalBack && document.hasFocus();
        } catch (_) { return false; }
    }
    function matchesNative() {
        return !window.KaviModalBack || (nativeAck?.id === (active?.id || '') && nativeAck?.epoch === epoch);
    }
    function syncNative() {
        const id = active?.id || '';
        if (!window.KaviModalBack) { nativeAck = {id, epoch}; return; }
        if (nativeRequest?.id === id && nativeRequest?.epoch === epoch) return;
        nativeRequest = {id, epoch};
        window.KaviModalBack.setOwner(id, epoch);
    }
    function focusable(target, dialog = null) {
        if (!target?.isConnected || target.disabled || !target.getClientRects().length
            || typeof target.focus !== 'function') return false;
        const inert = target.closest('[inert]');
        // A showModal dialog escapes its inert ancestor, but not an inert subtree of its own.
        return !inert || (inert === inertBody && dialog?.open && dialog.contains(target));
    }
    function restoreFocus() {
        if (active || checkpointHeld || !matchesNative()) return;
        releaseInput();
        if (waiting || !foreground()) return;
        const current = document.activeElement;
        if (current !== document.body && current !== document.documentElement && !current?.closest('dialog') && focusable(current)) {
            returnFocus = null; returnScope = null;
            return;
        }
        let target = returnFocus;
        if (!focusable(target) && returnScope?.isConnected) {
            target = Array.from(returnScope.querySelectorAll('button:not(:disabled),input:not(:disabled),select:not(:disabled),[tabindex="0"]')).find(focusable);
        }
        returnFocus = null; returnScope = null;
        if (focusable(target)) target.focus({preventScroll: true});
    }
    function focusDialog(dialog) {
        const initial = dialog.querySelector('[autofocus]:not(:disabled)');
        (focusable(initial, dialog) ? initial : dialog).focus({preventScroll: true});
    }
    function repairFocus(presentation) {
        const dialog = presentation.dialog;
        if (active !== presentation || !dialog.open || !foreground() || !matchesNative()) return;
        const target = document.activeElement;
        if (!dialog.contains(target) || !focusable(target, dialog)) focusDialog(dialog);
    }
    function cancel(id, expectedEpoch, node = active?.dialog) {
        const presentation = active;
        if (!presentation || presentation.id !== id || presentation.epoch !== expectedEpoch
            || presentation.cancelling) return false;
        node ||= presentation.dialog || document.getElementById(id);
        if (!node?.isConnected || document.getElementById(id) !== node
            || (presentation.dialog && presentation.dialog !== node)) return false;
        presentation.cancelling = true;
        try {
            dioxus.send({id, epoch: expectedEpoch});
            dioxus.recv().then(reply => {
                if (active === presentation && reply.id === id && reply.epoch === expectedEpoch) {
                    presentation.cancelling = false;
                }
            }).catch(() => { if (active === presentation) presentation.cancelling = false; });
            return true;
        } catch (_) {
            presentation.cancelling = false;
            return false;
        }
    }
    function present() {
        if (!active || !foreground() || !matchesNative()) return;
        const dialog = document.getElementById(active.id);
        if (!(dialog instanceof HTMLDialogElement) || !dialog.isConnected) return;
        if (active.dialog !== dialog) {
            const presentation = active;
            presentation.dialog = dialog;
            presentation.onCancel = event => {
                event.preventDefault(); event.stopImmediatePropagation();
                if (active === presentation) cancel(presentation.id, presentation.epoch, dialog);
            };
            presentation.onClick = event => {
                const target = event.target.closest?.('[data-modal-cancel]');
                if (!target || !dialog.contains(target) || target.disabled) return;
                event.preventDefault(); event.stopImmediatePropagation();
                if (active === presentation) cancel(presentation.id, presentation.epoch, dialog);
            };
            // close() queues its event. It is never a user cancellation of a newer presentation.
            presentation.onClose = () => {
                if (active === presentation && !dialog.open) present();
            };
            dialog.addEventListener('cancel', presentation.onCancel);
            dialog.addEventListener('click', presentation.onClick, true);
            dialog.addEventListener('close', presentation.onClose);
            // A stable lease can replace progress with a chooser and remove the focused button.
            presentation.focusObserver = new MutationObserver(() => repairFocus(presentation));
            presentation.focusObserver.observe(dialog, {childList: true, subtree: true,
                attributes: true, attributeFilter: ['disabled', 'hidden']});
        }
        if (!dialog.open) {
            try {
                dialog.showModal();
                focusDialog(dialog);
            } catch (_) {
                // Keep selection conservative; a valid Back can still cancel the requested lease.
            }
        } else {
            repairFocus(active);
        }
    }
    function nativeReady(id, acknowledgedEpoch) {
        if (id !== (active?.id || '') || acknowledgedEpoch !== epoch) return;
        nativeAck = {id, epoch: acknowledgedEpoch};
        present(); restoreFocus();
    }
    function apply(nextEpoch, selected, pending, checkpoint) {
        if (!Number.isSafeInteger(nextEpoch) || nextEpoch < epoch) return;
        if (selected !== null && (!Array.isArray(selected) || selected.length !== 2
            || !['deletion', 'format', 'update'].includes(selected[1])
            || typeof selected[0] !== 'string'
            || !/^kavi-modal-(deletion|format|update)-[1-9][0-9]{0,19}$/.test(selected[0])
            || !selected[0].startsWith('kavi-modal-' + selected[1] + '-'))) return;
        const id = selected?.[0] || null;
        waiting = pending === true;
        checkpointHeld = checkpoint === true;
        if (checkpointHeld) holdInput();
        if (nextEpoch === epoch && id === (active?.id || null)) {
            present(); restoreFocus(); return;
        }
        const previous = active;
        if (!previous && id && !returnFocus) {
            returnFocus = document.activeElement;
            returnScope = returnFocus?.closest('.library,.settings-sheet,.book-search-ui,.reader')
                || document.querySelector('.library') || document.querySelector('.settings-sheet')
                || document.querySelector('.reader');
        }
        // Keep the background inert through DOM unmount as well as native handoff.
        if (previous || id) holdInput();
        epoch = nextEpoch;
        active = id ? {id, owner: selected[1], epoch, dialog: null, cancelling: false} : null;
        if (previous?.dialog) {
            previous.focusObserver.disconnect();
            previous.dialog.removeEventListener('cancel', previous.onCancel);
            previous.dialog.removeEventListener('click', previous.onClick, true);
            previous.dialog.removeEventListener('close', previous.onClose);
            if (previous.dialog.open) previous.dialog.close();
        }
        window.dispatchEvent(new Event('kavi:modal-state'));
        syncNative();
        present(); restoreFocus();
    }

    window.__kaviActiveModal = Object.freeze({
        get blocked() { return active !== null || inputHeld; },
        get epoch() { return epoch; },
        get owner() { return active?.owner || null; },
        get id() { return active?.id || null; },
        apply, cancel, nativeReady
    });
    window.addEventListener('keydown', event => {
        if (event.key !== 'Escape') return;
        if (event.repeat && (escapeHeld || active || inputHeld)) {
            escapeHeld = true;
            event.preventDefault(); event.stopImmediatePropagation(); return;
        }
        // A new non-repeating keydown also recovers a keyup lost on window blur.
        escapeHeld = false;
        if (!active) return;
        escapeHeld = true;
        event.preventDefault(); event.stopImmediatePropagation();
        cancel(active.id, active.epoch, active.dialog);
    }, true);
    window.addEventListener('keyup', event => {
        if (event.key === 'Escape' && escapeHeld) {
            escapeHeld = false;
            event.preventDefault(); event.stopImmediatePropagation();
        }
    }, true);
    if (!('inert' in HTMLElement.prototype)) {
        const blockHandoff = event => {
            if (!inputHeld) return;
            const dialog = active?.dialog;
            if (dialog?.open && dialog.isConnected && event.target instanceof Node && dialog.contains(event.target)) return;
            if (event.cancelable) event.preventDefault();
            event.stopImmediatePropagation();
        };
        for (const type of ['pointerdown', 'pointerup', 'click', 'auxclick', 'contextmenu',
            'touchstart', 'touchmove', 'wheel', 'keydown', 'keyup', 'beforeinput', 'submit']) {
            window.addEventListener(type, blockHandoff, {capture: true, passive: false});
        }
    }
    const resume = () => { present(); restoreFocus(); };
    window.addEventListener('kavi:window-state', resume);
    window.addEventListener('focus', resume);
    document.addEventListener('visibilitychange', resume);
    window.dispatchEvent(new Event('kavi:modal-ready'));
})();
