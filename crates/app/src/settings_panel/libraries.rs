//! The "Libraries" settings section (P-010): a list of added ones, addition
//! via a picker with dedup, deletion by long tap through the mobile context menu.

use dioxus::prelude::*;

mod browser;
mod calibre;
mod fields;
mod smb;

use crate::i18n::tr;
use crate::library::backend;
use crate::settings::{LibraryDef, Settings};

/// Long-tap duration before the context menu, in ms (mobile convention).
const LONG_TAP_MS: u64 = 550;

/// The "Libraries" section: a list card (folder name + URI) ABOVE the
/// "Add library" button. A long tap on a row opens the deletion context
/// menu; re-adding the same folder is a silent no-op (dedup by the
/// canonicalized path).
#[allow(
    clippy::too_many_lines,
    reason = "linear RSX layout of the section: list, two menus, two modals"
)]
pub fn libraries_section(mut cfg: Signal<Settings>, libraries: &[LibraryDef]) -> Element {
    // id of the library whose deletion context menu is open.
    let mut menu_for = use_signal(|| None::<u32>);
    // Menu for choosing the type of library to add (P-011).
    let mut add_menu = use_signal(|| false);
    // Android: the built-in folder picker over the settings (T-007).
    #[cfg(target_os = "android")]
    let mut dir_pick = use_signal(|| false);
    // Library properties (P-011): id of the open modal.
    let mut props_for = use_signal(|| None::<u32>);
    let mut smb_form = use_signal(|| false);
    let mut smb_edit = use_signal(|| None::<LibraryDef>);
    let mut calibre_form = use_signal(|| false);
    let mut calibre_edit = use_signal(|| None::<LibraryDef>);
    let mut credential_error = use_signal(|| None::<String>);
    let mut removal_task = use_signal(|| None::<dioxus::core::Task>);
    use_drop(move || {
        if let Some(task) = removal_task.take() {
            task.cancel();
        }
    });
    // Press generation: pointer up/leave increments it — the deferred long-tap
    // timer sees the mismatch and does not open the menu.
    let mut press_gen = use_signal(|| 0u64);

    rsx! {
        div { class: "set-group", {tr("libset.group")} }
        if let Some(error) = calibre::persistence::last_error().map(backend::calibre::error::Error::message).or_else(&*credential_error) {
            div { class: "lib-test-err", role: "alert", "{error}" }
        }
        div { class: "set-card",
            if libraries.is_empty() {
                div { class: "set-row",
                    span { class: "set-hint", {tr("libset.empty")} }
                }
            }
            for lib in libraries.iter().cloned() {
                {
                    let name = backend::uri_display_name(&lib.uri);
                    let uri = backend::calibre::source::Source::parse(&lib.uri)
                        .map_or_else(|_| lib.uri.clone(), |_| "Calibre".to_owned());
                    let unavailable = backend::uri_root(&lib.uri).is_none();
                    let id = lib.id;
                    rsx! {
                        div {
                            key: "{id}",
                            class: if unavailable { "set-row lib-def unavailable" } else { "set-row lib-def" },
                            onpointerdown: move |_| {
                                let gen0 = press_gen() + 1;
                                press_gen.set(gen0);
                                spawn(async move {
                                    tokio::time::sleep(std::time::Duration::from_millis(LONG_TAP_MS)).await;
                                    if press_gen() == gen0 {
                                        menu_for.set(Some(id));
                                    }
                                });
                            },
                            onpointerup: move |_| press_gen.set(press_gen() + 1),
                            onpointerleave: move |_| press_gen.set(press_gen() + 1),
                            span { class: "set-label",
                                div { "{name}" }
                                div { class: "lib-def-uri", "{uri}" }
                            }
                            if unavailable {
                                span { class: "set-hint", {tr("libset.unavailable")} }
                            }
                        }
                    }
                }
            }
            div { class: "set-row",
                span { class: "set-label", "" }
                div { class: "set-ctl",
                    button {
                        class: "set-btn",
                        disabled: calibre::persistence::busy(),
                        onclick: move |_| { if !calibre::persistence::busy() { add_menu.set(true); } },
                        {tr("libset.add")}
                    }
                }
            }
        }
        // Menu for choosing the type of library to add (P-011).
        if add_menu() {
            div { class: "picker-shade", onclick: move |_| add_menu.set(false) }
            div { class: "lib-menu",
                button {
                    onclick: move |_| {
                        add_menu.set(false);
                        #[cfg(not(any(target_os = "android", target_os = "ios")))]
                        if let Some(dir) = crate::settings::pick_library_dir() {
                            add_library(&mut cfg, &dir);
                        }
                        #[cfg(target_os = "android")]
                        {
                            // "All files access" — same as the legacy section;
                            // after enabling it, tap "Folder…" again.
                            if crate::storage::has_all_files_access() {
                                dir_pick.set(true);
                            } else {
                                crate::storage::request_all_files_access();
                            }
                        }
                    },
                    {tr("libset.folder_btn")}
                }
                button {
                    onclick: move |_| {
                        add_menu.set(false);
                        smb_form.set(true);
                    },
                    {tr("libset.smb_share")}
                }
                button { onclick: move |_| { add_menu.set(false); calibre_edit.set(None); calibre_form.set(true); }, {tr("calibre.add")} }
                button { class: "lib-menu-cancel", onclick: move |_| add_menu.set(false), {tr("common.cancel")} }
            }
        }
        if smb_form() {
            smb::SmbForm { cfg, initial: smb_edit(), on_close: move |()| { smb_form.set(false); smb_edit.set(None); } }
        }
        if calibre_form() {
            calibre::CalibreForm { cfg, initial: calibre_edit(), on_close: move |()| { calibre_form.set(false); calibre_edit.set(None); } }
        }
        // Android: folder picker for a local library (T-007).
        {
            {
                #[cfg(target_os = "android")]
                { android_dir_pick(cfg, dir_pick) }
                #[cfg(not(target_os = "android"))]
                { android_dir_pick(cfg, ()) }
            }
        }
        // Deletion context menu (a mobile action sheet over the settings).
        if let Some(id) = menu_for() {
            div { class: "picker-shade", onclick: move |_| menu_for.set(None) }
            div { class: "lib-menu",
                button {
                    onclick: move |_| {
                        if calibre::persistence::busy() { return; }
                        menu_for.set(None);
                        let uri = cfg.peek().libraries.iter().find(|l| l.id == id).map(|l| l.uri.clone());
                        let Some(uri) = uri else { return };
                        let lib = cfg.peek().libraries.iter().find(|lib| lib.id == id).cloned();
                        if backend::calibre::source::Source::parse(&uri).is_ok() {
                            calibre_edit.set(lib);
                            calibre_form.set(true);
                        } else if crate::library::backend::smb::parse(&uri).is_some() {
                            smb_edit.set(lib);
                            smb_form.set(true);
                        } else {
                            // Local: a simple properties card (path).
                            props_for.set(Some(id));
                        }
                    },
                    {tr("libset.props")}
                }
                button {
                    class: "lib-menu-del",
                    onclick: move |_| {
                        use crate::library::creds::{store, CredentialStore as _};
                        if calibre::persistence::busy() { return; }
                        let lib = cfg.peek().libraries.iter().find(|lib| lib.id == id).cloned();
                        if let Some(lib) = lib.filter(|lib| backend::calibre::source::Source::parse(&lib.uri).is_ok()) {
                            menu_for.set(None);
                            credential_error.set(None);
                            let receive = match calibre::persistence::remove(cfg, lib) {
                                Ok(receive) => receive,
                                Err(error) => { credential_error.set(Some(error.message())); return; }
                            };
                            let task = spawn(async move {
                                let result = receive.await.unwrap_or(Err(backend::calibre::error::Error::Storage));
                                match result {
                                    Ok(()) => {},
                                    Err(error) => credential_error.set(Some(error.message())),
                                }
                            });
                            removal_task.set(Some(task));
                            return;
                        }
                        // The credentials of the deleted library are purged from the store.
                        if let Some(uri) = cfg.peek().libraries.iter().find(|l| l.id == id).map(|l| l.uri.clone()) {
                            store().delete(&uri);
                        }
                        cfg.with_mut(|c| c.libraries.retain(|l| l.id != id));
                        menu_for.set(None);
                    },
                    {tr("libset.delete")}
                }
                button { class: "lib-menu-cancel", onclick: move |_| menu_for.set(None), {tr("common.cancel")} }
            }
        }
        // Properties of a LOCAL library (P-011): name + read-only path
        // (smb opens the SAME add/edit form — T-006).
        if let Some(id) = props_for() {
            {
                let lib = cfg.peek().libraries.iter().find(|l| l.id == id).cloned();
                if let Some(lib) = lib {
                    let name = backend::uri_display_name(&lib.uri);
                    let path = backend::uri_root(&lib.uri).unwrap_or(lib.uri);
                    rsx! {
                        div { class: "picker-shade", onclick: move |_| props_for.set(None) }
                        div { class: "lib-form",
                            div { class: "lib-form-title", "{name}" }
                            div { class: "set-row",
                                span { class: "set-label", {tr("libset.field.folder")} }
                                span { class: "lib-props-uri", "{path}" }
                            }
                            div { class: "lib-form-actions",
                                button { class: "set-btn muted", onclick: move |_| props_for.set(None), {tr("common.close")} }
                            }
                        }
                    }
                } else {
                    rsx! {}
                }
            }
        }
    }
}

/// Android: render the built-in folder picker over the settings (T-007).
#[cfg(target_os = "android")]
fn android_dir_pick(mut cfg: Signal<Settings>, mut open: Signal<bool>) -> Element {
    if !open() {
        return rsx! {};
    }
    rsx! {
        super::dir_select::DirSelect {
            start: crate::storage::storage_root(),
            on_pick: move |dir: String| add_library(&mut cfg, &dir),
            on_close: move |()| open.set(false),
        }
    }
}

/// Other platforms: the folder picker is the native rfd, so no separate render is needed.
#[cfg(not(target_os = "android"))]
#[allow(
    clippy::needless_pass_by_value,
    reason = "signature shared with the android branch"
)]
fn android_dir_pick(_cfg: Signal<Settings>, _open: ()) -> Element {
    rsx! {}
}

/// Add a library from the selected folder: a canonicalized path, dedup against
/// existing roots (via the backends) — no duplicate is produced.
fn add_library(cfg: &mut Signal<Settings>, dir: &str) {
    let canon = std::fs::canonicalize(dir)
        .map_or_else(|_| dir.to_owned(), |p| p.to_string_lossy().into_owned());
    let dup = cfg
        .peek()
        .libraries
        .iter()
        .any(|l| backend::uri_root(&l.uri).is_some_and(|root| root == canon));
    if dup {
        #[cfg(all(debug_assertions, feature = "trace_logs"))]
        tracing::debug!(%canon, "library already added — not creating a duplicate");
        return;
    }
    cfg.with_mut(|c| {
        let id = c.next_library_id();
        c.libraries.push(LibraryDef {
            id,
            uri: backend::local::uri_from_path(&canon),
        });
    });
}
