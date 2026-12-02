//! Calibre connection editor. Probes and results are owned by this mounted form.

pub(super) mod persistence;

use super::fields::ClipField;
use crate::library::{
    backend::calibre::{
        client,
        error::Error,
        source::{base_url, Source},
    },
    creds::calibre::{self as credentials, Credentials},
};
use crate::{
    i18n::tr,
    settings::{LibraryDef, Settings},
};
use dioxus::core::{CapturedError, Task};
use dioxus::prelude::*;

/// Immutable account/transport revision used to fence edited or cancelled probes.
#[derive(Clone, PartialEq, Eq)]
struct Draft {
    base: String,
    credentials: Option<Credentials>,
}

/// Configure one library after a successful library-info probe and verified credential write.
#[component]
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
#[allow(
    clippy::too_many_lines,
    reason = "One ordered form owns discovery, selection and save state"
)]
pub(super) fn CalibreForm(
    cfg: Signal<Settings>,
    #[props(!optional)] initial: Option<LibraryDef>,
    on_close: EventHandler<()>,
) -> Element {
    let original = use_hook(|| initial);
    let source = use_hook(|| {
        original
            .as_ref()
            .and_then(|lib| Source::parse(&lib.uri).ok())
    });
    let base = use_signal(|| {
        source
            .as_ref()
            .map_or_else(String::new, |s| s.base().to_owned())
    });
    let mut selected = use_signal(|| {
        source
            .as_ref()
            .map_or_else(String::new, |s| s.library().to_owned())
    });
    let mut user = use_signal(String::new);
    let mut password = use_signal(String::new);
    let mut anonymous = use_signal(|| true);
    let mut saved = use_signal(|| None::<Credentials>);
    let mut initialized = use_signal(|| original.is_none());
    let mut form_error = use_signal(|| None::<Error>);
    let mut save_task = use_signal(|| None::<Task>);
    let mut saving = use_signal(|| false);
    let clip_menu = use_signal(|| None::<u32>);
    let original_for_read = original.clone(); // The blocking read owns only this source locator.
    let stored = use_resource(move || {
        let original = original_for_read.clone();
        async move {
            match original {
                Some(lib) => tokio::task::spawn_blocking(move || credentials::load(&lib.uri))
                    .await
                    .map_err(|_| Error::Storage)?,
                None => Ok(None),
            }
        }
    });
    use_effect(move || {
        if *initialized.peek() {
            return;
        }
        if let Some(result) = stored.read().as_ref() {
            match result {
                Ok(creds) => {
                    if let Some(creds) = creds {
                        anonymous.set(false);
                        user.set(creds.user.clone());
                        saved.set(Some(creds.clone())); // Retained for explicit same-origin empty-password edits.
                    }
                    initialized.set(true);
                }
                Err(error) => form_error.set(Some(*error)),
            }
        }
    });
    let saved_base = use_hook(|| source.as_ref().map(|s| s.base().to_owned()));
    let retains_password = use_memo(move || {
        saved.read().as_ref().is_some_and(|creds| {
            creds.user == user()
                && base_url(&base()).ok().as_ref().map(reqwest::Url::as_str)
                    == saved_base.as_deref()
        })
    });
    let draft = use_memo(move || {
        let base = base();
        let password = password();
        let user = user();
        let credentials = if anonymous() {
            None
        } else {
            let retained = saved.read();
            let retained = retained
                .as_ref()
                .filter(|_| password.is_empty() && retains_password());
            Some(Credentials::new(
                user,
                retained.map_or(password, |creds| creds.password.clone()),
            ))
        };
        Draft { base, credentials }
    });
    let mut probed = use_signal(|| None::<Draft>);
    let mut probe = use_action(|input: Draft| async move {
        let result = client::discover(&input.base, input.credentials.as_ref()).await;
        Ok::<_, CapturedError>((input, result))
    });
    use_effect(move || {
        let current = draft();
        if probed
            .peek()
            .as_ref()
            .is_some_and(|previous| previous != &current)
        {
            probe.cancel();
            probed.set(None);
        }
    });
    use_effect(move || {
        let Some(result) = probe.value().and_then(Result::ok) else {
            return;
        };
        let result = result.read();
        if result.0 != draft() {
            return;
        }
        if let Ok(info) = &result.1 {
            if !info
                .libraries
                .iter()
                .any(|library| library.id == *selected.peek())
            {
                selected.set(info.default_library.clone());
            }
        }
    });
    use_drop(move || {
        if let Some(task) = save_task.take() {
            task.cancel();
        }
    });
    // A result is valid only for this exact account/base revision, never just its URL.
    let result = probe.value().and_then(Result::ok).and_then(|value| {
        let value = value.read();
        (value.0 == draft()).then(|| value.1.clone())
    });
    let discovery = result.as_ref().and_then(|value| value.as_ref().ok());
    let busy = saving() || persistence::busy();
    let original_for_save = original.clone();
    let result_for_save = result.clone(); // The callback retains this bounded verified library list.
    let start_save = move |_| {
        if probe.pending() || probed.peek().as_ref() != Some(&draft()) {
            form_error.set(Some(Error::SourceChanged));
            return;
        }
        let Some(Ok(info)) = result_for_save.clone() else {
            return;
        };
        let chosen = selected();
        if !info.libraries.iter().any(|library| library.id == chosen) {
            return;
        }
        let source = match Source::new(&info.base, &chosen) {
            Ok(source) => source,
            Err(error) => {
                form_error.set(Some(error));
                return;
            }
        };
        let input = draft();
        let original = original_for_save.clone();
        if let Err(error) = persistence::can_save(&cfg.peek(), original.as_ref(), &source.locator())
        {
            form_error.set(Some(error));
            return;
        }
        saving.set(true);
        form_error.set(None);
        let receive = match persistence::save(cfg, original, source.locator(), input.credentials) {
            Ok(receive) => receive,
            Err(error) => {
                form_error.set(Some(error));
                saving.set(false);
                return;
            }
        };
        let task = spawn(async move {
            let result = receive.await.unwrap_or(Err(Error::Storage));
            match result {
                Ok(()) => {
                    password.set(String::new());
                    on_close.call(());
                }
                Err(error) => {
                    form_error.set(Some(error));
                    saving.set(false);
                }
            }
        });
        save_task.set(Some(task));
    };
    rsx! {
        div { class: "picker-shade", onclick: move |_| { if !saving() { on_close.call(()); } } }
        div { class: "lib-form calibre-form", role: "dialog", aria_modal: "true", aria_label: tr("calibre.title"),
            div { class: "lib-form-title", {tr("calibre.title")} }
            fieldset { disabled: busy || !initialized(), style: "border:0;padding:0;margin:0;min-width:0",
                div { class: "set-row",
                    label { class: "set-label", r#for: "calibre-base", {tr("calibre.base")} }
                    ClipField { field_id: "calibre-base", value: base, menu: clip_menu, id: 10, placeholder: "server.example:8080" }
                }
                div { class: "set-row",
                    label { class: "set-label", r#for: "calibre-anonymous", {tr("libset.field.anon")} }
                    input { id: "calibre-anonymous", r#type: "checkbox", checked: anonymous(), onchange: move |e| anonymous.set(e.checked()) }
                }
                if !anonymous() {
                    div { class: "set-row",
                        label { class: "set-label", r#for: "calibre-user", {tr("libset.field.login")} }
                        ClipField { field_id: "calibre-user", value: user, menu: clip_menu, id: 11 }
                    }
                    div { class: "set-row",
                        label { class: "set-label", r#for: "calibre-password", {tr("libset.field.password")} }
                        ClipField { field_id: "calibre-password", value: password, menu: clip_menu, id: 12, password: true,
                            placeholder: if retains_password() { tr("libset.pass_saved") } else { String::new() } }
                    }
                }
                if let Some(info) = discovery {
                    div { class: "set-row",
                        label { class: "set-label", r#for: "calibre-library", {tr("calibre.library")} }
                        select { id: "calibre-library", class: "set-field lib-input", value: selected(), onchange: move |e| selected.set(e.value()),
                            option { value: "", selected: !info.libraries.iter().any(|library| library.id == selected()), {tr("calibre.choose")} }
                            for library in &info.libraries {
                                option { key: "{library.id}", value: "{library.id}", selected: library.id == selected(), "{library.name}" }
                            }
                        }
                    }
                }
            }
            if !initialized() && form_error().is_none() { div { class: "set-hint", {tr("common.loading")} } }
            if let Some(error) = form_error().or_else(|| result.as_ref().and_then(|r| r.as_ref().err().copied())) {
                div { class: "lib-test-err", role: "alert", {error.message()} }
            } else if let Some(info) = discovery {
                div { class: "lib-test-ok", role: "status",
                    div { {tr("calibre.connected")} }
                    div { class: "calibre-transport", "{info.base}" }
                }
            }
            div { class: "lib-form-actions",
                button { class: "set-btn muted", disabled: busy, onclick: move |_| on_close.call(()), {tr("common.cancel")} }
                button { class: "set-btn", disabled: busy || !initialized(),
                    onclick: move |_| {
                        form_error.set(None);
                        let input = draft();
                        probed.set(Some(input.clone())); // The saved revision fences action output after edits.
                        probe.call(input);
                    },
                    if probe.pending() { {tr("libset.testing")} } else { {tr("libset.test")} }
                }
                button { class: "set-btn", disabled: busy || discovery.is_none() || !discovery.is_some_and(|info| info.libraries.iter().any(|library| library.id == selected())),
                    onclick: start_save,
                    if busy { {tr("common.loading")} } else if original.is_some() { {tr("common.save")} } else { {tr("common.add")} }
                }
            }
        }
    }
}
