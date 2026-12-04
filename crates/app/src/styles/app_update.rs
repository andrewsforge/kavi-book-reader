//! The global update surface shares the reader's palette without inheriting book typography.

/// Dialog styles belong to the update host, outside the reader's layout scopes.
pub const CSS: &str = r"
.kavi-update-dialog {
    --update-panel: var(--sheet-bg, #faf5ea);
    --update-text: var(--ui-fg, #282119);
    --update-muted: var(--ui-muted, #625749);
    --update-border: var(--ui-border, #c8b9a2);
    --update-note: #f0e7d7;
    --update-accent: #644d30;
    --update-accent-text: #fffaf0;
    box-sizing: border-box;
    inline-size: min(36rem, calc(100% - 1.5rem));
    max-inline-size: none;
    max-block-size: calc(100vh - 1.5rem);
    max-block-size: calc(100dvh - 1.5rem);
    margin: auto;
    padding: 0;
    overflow: hidden;
    border: 1px solid var(--update-border);
    border-radius: .9rem;
    background: var(--update-panel);
    color: var(--update-text);
    box-shadow: 0 1.2rem 3.2rem #100d0960;
    font-family: var(--ui-font, system-ui, sans-serif);
    font-size: 1rem;
    line-height: 1.5;
    overflow-wrap: anywhere;
}
.kavi-update-dialog[open] { display: grid; grid-template-rows: auto minmax(0, 1fr) auto; }
.kavi-update-dialog::backdrop { background: #17120ac2; }
body:has(.reader.ui-dark) .kavi-update-dialog {
    --update-panel: #282520;
    --update-text: #f4ebdc;
    --update-muted: #d3c4ae;
    --update-border: #726452;
    --update-note: #353029;
    --update-accent: #e6c594;
    --update-accent-text: #272018;
    color-scheme: dark;
}
.kavi-update-header {
    display: grid;
    grid-template-columns: auto minmax(0, 1fr);
    align-items: start;
    gap: .85rem;
    padding: clamp(.85rem, 3vw, 1.4rem);
    padding-block-end: .75rem;
}
.kavi-update-icon {
    display: grid;
    place-items: center;
    inline-size: 2.45rem;
    block-size: 2.45rem;
    border-radius: .58rem;
    background: var(--update-note);
    color: var(--update-accent);
}
.kavi-update-icon svg { inline-size: 1.35rem; block-size: 1.35rem; }
.kavi-update-header h2 { margin: 0; font-size: 1.28rem; line-height: 1.25; }
.kavi-update-header p { margin: .25rem 0 0; color: var(--update-muted); }
.kavi-update-content {
    min-block-size: 0;
    overflow: auto;
    overscroll-behavior: contain;
    padding: .3rem clamp(.85rem, 3vw, 1.4rem) 1rem;
}
.kavi-update-facts {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(min(100%, 8rem), 1fr));
    gap: .65rem;
    margin: 0 0 .85rem;
}
.kavi-update-facts div { min-inline-size: 0; padding: .55rem .7rem; background: var(--update-note); border-radius: .45rem; }
.kavi-update-facts dt { color: var(--update-muted); font-size: .82em; }
.kavi-update-facts dd { margin: .15rem 0 0; font-weight: 650; font-variant-numeric: tabular-nums; }
.kavi-update-content h3 { margin: .7rem 0 .3rem; font-size: 1rem; }
.kavi-update-notes { margin: 0; white-space: pre-wrap; overflow-wrap: anywhere; }
.kavi-update-hint { color: var(--update-muted); margin: .7rem 0 0; font-size: .88em; }
.kavi-update-status { margin: .2rem 0 .5rem; }
.kavi-update-status[role=alert] { font-weight: 650; }
.kavi-update-status:empty, .kavi-update-hint:empty { margin: 0; }
.kavi-update-content progress { inline-size: 100%; max-inline-size: none; accent-color: var(--update-accent); }
.kavi-update-actions {
    display: flex;
    justify-content: flex-end;
    flex-wrap: wrap;
    gap: .5rem;
    padding: .75rem clamp(.85rem, 3vw, 1.4rem);
    border-block-start: 1px solid var(--update-border);
}
.kavi-update-actions button {
    box-sizing: border-box;
    max-inline-size: 100%;
    min-block-size: 44px;
    padding: .48rem .85rem;
    border: 1px solid var(--update-border);
    border-radius: .45rem;
    background: var(--update-panel);
    color: var(--update-text);
    font: inherit;
    font-weight: 600;
    white-space: normal;
    overflow-wrap: anywhere;
    cursor: pointer;
}
.kavi-update-actions .kavi-update-primary {
    border-color: var(--update-accent);
    background: var(--update-accent);
    color: var(--update-accent-text);
}
.kavi-update-actions button:focus-visible { outline: 2px solid var(--update-accent); outline-offset: 3px; }
.kavi-update-actions button:disabled { opacity: .58; cursor: default; }
@media (max-width: 24rem) {
    .kavi-update-actions button { flex: 1 1 100%; }
}
@media (max-height: 26rem) {
    .kavi-update-header { padding-block-start: .65rem; padding-block-end: .45rem; }
    .kavi-update-icon { inline-size: 1.9rem; block-size: 1.9rem; }
    .kavi-update-actions { padding-block: .45rem; }
}
@media (prefers-reduced-motion: reduce) {
    .kavi-update-dialog, .kavi-update-dialog * { animation: none; transition: none; }
}
";
