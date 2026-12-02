//! SMB configuration persistence; existing records and URI semantics are unchanged.

use super::fields::ClipField;
use crate::i18n::tr;
use crate::library::backend;
use crate::settings::{LibraryDef, Settings};
use dioxus::prelude::*;

/// Save the properties of an SMB library (the single form, edit mode):
/// the URI is rebuilt (the id is preserved), and the credentials are moved under the new key.
#[allow(clippy::too_many_arguments, reason = "fields of a single form")]
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) fn save_smb_library(
    cfg: &mut Signal<Settings>,
    id: u32,
    host: &str,
    share: &str,
    path: &str,
    anon: bool,
    user: &str,
    pass: &str,
    domain: &str,
) -> bool {
    use crate::library::creds::{store, CredentialStore as _, SmbCreds};
    let host = host.trim();
    let share = share.trim().trim_matches('/');
    let path = path.trim().trim_matches('/');
    if host.is_empty() || share.is_empty() {
        return false;
    }
    let new_uri = if path.is_empty() {
        format!("smb://{host}/{share}")
    } else {
        format!("smb://{host}/{share}/{path}")
    };
    let Some(canon) = backend::uri_root(&new_uri) else {
        return false;
    };
    let old_uri = cfg
        .peek()
        .libraries
        .iter()
        .find(|l| l.id == id)
        .map(|l| l.uri.clone());
    let Some(old_uri) = old_uri else { return false };
    // Empty password input = keep the stored one (read BEFORE changing the key).
    let prev = store()
        .get(&old_uri)
        .or_else(|| store().get(&canon))
        .unwrap_or_default();
    if old_uri != canon {
        store().delete(&old_uri);
    }
    if anon {
        store().delete(&canon);
    } else {
        let password = if pass.is_empty() {
            prev.password
        } else {
            pass.to_owned()
        };
        store().set(
            &canon,
            &SmbCreds {
                user: user.trim().to_owned(),
                password,
                domain: domain.trim().to_owned(),
            },
        );
    }
    cfg.with_mut(|c| {
        if let Some(lib) = c.libraries.iter_mut().find(|l| l.id == id) {
            lib.uri = canon;
        }
    });
    true
}

/// Add an SMB library: a canonical URI, dedup, credentials in the OS keystore
/// (P-011). Returns success (to close the form); empty host/share — no-op.
#[allow(clippy::too_many_arguments, reason = "fields of a single form")]
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) fn add_smb_library(
    cfg: &mut Signal<Settings>,
    host: &str,
    share: &str,
    path: &str,
    anon: bool,
    user: &str,
    pass: &str,
    domain: &str,
) -> bool {
    use crate::library::creds::{store, CredentialStore as _, SmbCreds};
    let host = host.trim();
    let share = share.trim().trim_matches('/');
    let path = path.trim().trim_matches('/');
    if host.is_empty() || share.is_empty() {
        return false;
    }
    let uri = if path.is_empty() {
        format!("smb://{host}/{share}")
    } else {
        format!("smb://{host}/{share}/{path}")
    };
    let Some(canon) = backend::uri_root(&uri) else {
        return false;
    };
    let dup = cfg
        .peek()
        .libraries
        .iter()
        .any(|l| backend::uri_root(&l.uri).is_some_and(|root| root == canon));
    if dup {
        #[cfg(all(debug_assertions, feature = "trace_logs"))]
        tracing::debug!("smb library already added — not creating a duplicate");
        return true;
    }
    if anon {
        store().delete(&canon);
    } else {
        store().set(
            &canon,
            &SmbCreds {
                user: user.trim().to_owned(),
                password: pass.to_owned(),
                domain: domain.trim().to_owned(),
            },
        );
    }
    cfg.with_mut(|c| {
        let id = c.next_library_id();
        c.libraries.push(LibraryDef { id, uri: canon });
    });
    true
}

/// Existing SMB add/edit form; state is owned only while the form is mounted.
#[component]
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) fn SmbForm(
    mut cfg: Signal<Settings>,
    #[props(!optional)] initial: Option<LibraryDef>,
    on_close: EventHandler<()>,
) -> Element {
    // Whether the SMB-library form is open; mode: None — adding,
    // Some(id) — properties/editing of an existing one (a SINGLE form, T-006).
    let mut smb_edit = use_signal(|| initial.as_ref().map(|lib| lib.id));
    let defaults = use_hook(|| {
        let location = initial
            .as_ref()
            .and_then(|lib| backend::smb::parse(&lib.uri));
        let credentials = initial
            .as_ref()
            .and_then(|lib| {
                use crate::library::creds::CredentialStore as _;
                crate::library::creds::store().get(&lib.uri)
            })
            .unwrap_or_default();
        (location, credentials)
    });
    let smb_host = use_signal(|| {
        defaults
            .0
            .as_ref()
            .map_or_else(String::new, |loc| loc.host.clone())
    });
    let smb_share = use_signal(|| {
        defaults
            .0
            .as_ref()
            .map_or_else(String::new, |loc| loc.share.clone())
    });
    let smb_path = use_signal(|| {
        defaults
            .0
            .as_ref()
            .map_or_else(String::new, |loc| loc.path.clone())
    });
    let mut smb_anon = use_signal(|| defaults.1.is_anonymous());
    let smb_user = use_signal(|| defaults.1.user.clone());
    let mut smb_pass = use_signal(String::new);
    let smb_domain = use_signal(|| defaults.1.domain.clone());
    // Connection test (T-006): None — not started, Some(Ok/Err) — the result.
    let mut smb_test = use_signal(|| None::<Result<String, String>>);
    let mut smb_testing = use_signal(|| false);
    // Share browser (T-006): open/level (None=share list)/items/busy.
    let mut br_open = use_signal(|| false);
    let mut br_share = use_signal(|| None::<String>);
    let mut br_path = use_signal(String::new);
    let mut br_items = use_signal(Vec::<String>::new);
    let mut br_busy = use_signal(|| false);
    let mut br_err = use_signal(|| None::<String>);
    let form_creds = move || {
        use crate::library::creds::{store, CredentialStore as _, SmbCreds};
        let mut creds = SmbCreds {
            user: if smb_anon() {
                String::new()
            } else {
                smb_user().trim().to_owned()
            },
            password: if smb_anon() {
                String::new()
            } else {
                smb_pass()
            },
            domain: if smb_anon() {
                String::new()
            } else {
                smb_domain().trim().to_owned()
            },
        };
        // Edit mode: an empty password field = the STORED password from the
        // OS keystore (otherwise "Test"/"Browse" went with an empty one — Logon Failure).
        if !creds.is_anonymous() && creds.password.is_empty() {
            if let Some(id) = smb_edit() {
                if let Some(uri) = cfg
                    .peek()
                    .libraries
                    .iter()
                    .find(|l| l.id == id)
                    .map(|l| l.uri.clone())
                {
                    if let Some(prev) = store().get(&uri) {
                        creds.password = prev.password;
                    }
                }
            }
        }
        creds
    };
    // Load a browser level: share=None — the share list, otherwise the folders of path.
    let mut br_load = move |share: Option<String>, path: String| {
        let host = smb_host().trim().to_owned();
        if host.is_empty() {
            br_err.set(Some(tr("libset.err.server")));
            return;
        }
        br_busy.set(true);
        br_err.set(None);
        let creds = form_creds();
        spawn(async move {
            let res = match &share {
                None => crate::library::backend::smb::list_shares(&host, &creds).await,
                Some(sh) => crate::library::backend::smb::list_dirs(&host, sh, &path, &creds).await,
            };
            match res {
                Ok(items) => {
                    br_share.set(share);
                    br_path.set(path);
                    br_items.set(items);
                }
                Err(e) => br_err.set(Some(e)),
            }
            br_busy.set(false);
        });
    };
    let clip_menu = use_signal(|| None::<u32>);
    rsx! {
        // SMB-library form (P-011): host/share + anonymous or credentials.
            div { class: "picker-shade", onclick: move |_| on_close.call(()) }
            div { class: "lib-form",
                div { class: "lib-form-title",
                    if smb_edit().is_some() { {tr("libset.smb.props")} } else { {tr("libset.smb.title")} }
                }
                div { class: "set-row",
                    span { class: "set-label", {tr("libset.field.server")} }
                    ClipField { value: smb_host, menu: clip_menu, id: 1, placeholder: "nas.local" }
                }
                div { class: "set-row",
                    span { class: "set-label", {tr("libset.field.share")} }
                    ClipField { value: smb_share, menu: clip_menu, id: 2, placeholder: "share" }
                }
                div { class: "set-row",
                    span { class: "set-label", {tr("libset.field.folder")} }
                    ClipField { value: smb_path, menu: clip_menu, id: 3, placeholder: "/" }
                }
                div { class: "set-row",
                    span { class: "set-label", {tr("libset.field.anon")} }
                    input { r#type: "checkbox", checked: smb_anon(),
                        onchange: move |e| smb_anon.set(e.checked()) }
                }
                if !smb_anon() {
                    div { class: "set-row",
                        span { class: "set-label", {tr("libset.field.login")} }
                        ClipField { value: smb_user, menu: clip_menu, id: 4 }
                    }
                    div { class: "set-row",
                        span { class: "set-label", {tr("libset.field.password")} }
                        ClipField { value: smb_pass, menu: clip_menu, id: 5, password: true,
                            placeholder: if smb_edit().is_some() { tr("libset.pass_saved") } else { String::new() } }
                    }
                    div { class: "set-row",
                        span { class: "set-label", {tr("libset.field.domain")} }
                        ClipField { value: smb_domain, menu: clip_menu, id: 6, placeholder: tr("libset.domain_hint") }
                    }
                }
                if let Some(test) = smb_test() {
                    div { class: "set-row",
                        span { class: "set-label", "" }
                        match test {
                            Ok(msg) => rsx! { span { class: "lib-test-ok", "{msg}" } },
                            Err(e) => rsx! { span { class: "lib-test-err", "{e}" } },
                        }
                    }
                }
                div { class: "lib-form-actions",
                    button {
                        class: "set-btn muted",
                        onclick: move |_| {
                            on_close.call(());
                            smb_edit.set(None);
                        },
                        {tr("common.cancel")}
                    }
                    button {
                        class: "set-btn",
                        disabled: br_busy(),
                        onclick: move |_| {
                            // Browse: from the specified folder; if the share is empty — the share list.
                            br_open.set(true);
                            let sh = smb_share().trim().to_owned();
                            if sh.is_empty() {
                                br_load(None, String::new());
                            } else {
                                br_load(Some(sh), smb_path().trim().trim_matches('/').to_owned());
                            }
                        },
                        {tr("libset.browse")}
                    }
                    button {
                        class: "set-btn",
                        disabled: smb_testing(),
                        onclick: move |_| {
                            let host = smb_host().trim().to_owned();
                            let share = smb_share().trim().to_owned();
                            let path = smb_path().trim().trim_matches('/').to_owned();
                            if host.is_empty() || share.is_empty() {
                                smb_test.set(Some(Err(tr("libset.err.server_share"))));
                                return;
                            }
                            smb_testing.set(true);
                            smb_test.set(None);
                            let creds = form_creds();
                            spawn(async move {
                                let res = crate::library::backend::smb::test_connection(&host, &share, &path, &creds).await;
                                smb_test.set(Some(res.map(|n| format!("{} {n}", tr("libset.test_ok")))));
                                smb_testing.set(false);
                            });
                        },
                        if smb_testing() { {tr("libset.testing")} } else { {tr("libset.test")} }
                    }
                    button {
                        class: "set-btn",
                        onclick: move |_| {
                            let done = if let Some(id) = smb_edit() {
                                save_smb_library(
                                    &mut cfg, id,
                                    &smb_host(), &smb_share(), &smb_path(),
                                    smb_anon(), &smb_user(), &smb_pass(), &smb_domain(),
                                )
                            } else {
                                add_smb_library(
                                    &mut cfg,
                                    &smb_host(), &smb_share(), &smb_path(),
                                    smb_anon(), &smb_user(), &smb_pass(), &smb_domain(),
                                )
                            };
                            if done {
                                on_close.call(());
                                smb_edit.set(None);
                                smb_pass.set(String::new());
                                smb_test.set(None);
                            }
                        },
                        if smb_edit().is_some() { {tr("common.save")} } else { {tr("common.add")} }
                    }
                }
            }
        super::browser::Browser {
            br_open, br_share, br_path, br_items, br_busy, br_err, smb_share, smb_path,
            on_load: move |(share, path)| br_load(share, path),
        }
    }
}
