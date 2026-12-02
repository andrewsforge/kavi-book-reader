//! Font family selection for a settings row.
//!
//! The list is presets (stable stacks) + ALL fonts from the OS (see [`crate::fonts`],
//! the cross-platform `fontdb`; on Android — system fonts + the user `fonts`
//! folder). Desktop — the native `<select>`; Android/iOS — an overlay picker with
//! scrolling and touch gestures.

use dioxus::prelude::*;

/// Selector options: `(value, display name)` — presets on top, then OS
/// families (value = family name).
fn options() -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = crate::fonts::PRESETS
        .iter()
        .map(|(id, key)| ((*id).to_owned(), crate::i18n::tr(key)))
        .collect();
    for f in crate::fonts::system_fonts() {
        let source = crate::i18n::tr(&format!("font.source.{}", f.source.key()));
        let warning = if f.regular {
            String::new()
        } else {
            format!(" — {}", crate::i18n::tr("font.no_regular"))
        };
        out.push((f.id.clone(), format!("{} — {source}{warning}", f.name)));
    }
    out
}

/// A font selection row: a label on the left, a control on the right — the native
/// `<select>` on desktop or a button-field with an overlay picker on mobile OSes.
/// The selected family is reported via `on_pick` (writing to settings is the caller's job).
#[component]
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn FontSelect(label: String, value: String, on_pick: EventHandler<String>) -> Element {
    let opts = options();
    let selected =
        crate::fonts::resolve(&value).map_or_else(|| value.clone(), |family| family.id.clone());
    let unavailable = !crate::fonts::available(&value);
    let missing_name = if value.starts_with("font:") {
        crate::i18n::tr("font.saved")
    } else {
        value.clone()
    };

    // Desktop: the native select (the familiar system dropdown).
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    let control = rsx! {
        select { class: "set-select",
            onchange: move |e| on_pick.call(e.value()),
            if unavailable {
                option { value: "{value}", selected: true, disabled: true, "{missing_name} — {crate::i18n::tr(\"font.unavailable\")}" }
            }
            for (val, name) in opts.iter().cloned() {
                option { value: "{val}", selected: selected == val, "{name}" }
            }
        }
    };

    // Android/iOS: a button-field + a pop-up overlay picker over the settings panel.
    #[cfg(any(target_os = "android", target_os = "ios"))]
    let control = {
        let mut open = use_signal(|| false);
        let current_name = opts
            .iter()
            .find(|(val, _)| selected == *val)
            .map_or_else(|| missing_name.clone(), |(_, name)| name.clone());
        rsx! {
            button { class: "set-field", onclick: move |_| open.set(true), "{current_name} ▾" }
            if open() {
                div { class: "picker-shade", onclick: move |_| open.set(false) }
                div { class: "picker-sheet font-picker",
                    div { class: "picker-head",
                        span { class: "picker-title", "{label}" }
                        button { class: "picker-close", onclick: move |_| open.set(false), "✕" }
                    }
                    FontPreview { value: value.clone() }
                    div { class: "picker-list",
                        for (val, name) in opts.iter().cloned() {
                            button {
                                class: if selected == val { "picker-opt on" } else { "picker-opt" },
                                "aria-pressed": selected == val,
                                onclick: move |_| { on_pick.call(val.clone()); open.set(false); },
                                "{name}"
                                if selected == val { span { class: "font-check", "aria-hidden": "true", "✓" } }
                            }
                        }
                    }
                }
            }
        }
    };

    rsx! {
        div { class: "set-row",
            span { class: "set-label", "{label}" }
            div { class: "set-ctl", {control}
                if unavailable { span { class: "font-unavailable", {crate::i18n::tr("font.unavailable")} } }
            }
        }
    }
}

/// Preview only the selected family, not hundreds of eagerly decoded list rows.
#[component]
fn FontPreview(value: String) -> Element {
    let ready = use_resource(use_reactive!(|(value)| async move {
        if !crate::fonts::available(&value) {
            return false;
        }
        let Ok(stack) = serde_json::to_string(&crate::fonts::stack(&value)) else {
            return false;
        };
        let expected = crate::fonts::resolve(&value).map(|family| family.alias.as_str());
        let Ok(expected) = serde_json::to_string(&expected) else {
            return false;
        };
        let mut eval = document::eval(&format!(
            "try {{const stack={stack},expected={expected};const faces=(await Promise.all(['normal 400','normal 700','italic 400'].map(face=>document.fonts.load(face+' 20px '+stack)))).flat();dioxus.send(!expected||faces.some(face=>face.family.replaceAll(String.fromCharCode(34),'').replaceAll(String.fromCharCode(39),'')===expected&&face.status==='loaded'));}} catch(error) {{dioxus.send(false);}}"
        ));
        eval.recv::<bool>().await.unwrap_or(false)
    }));
    let failed = ready.read().as_ref() == Some(&false);
    rsx! {
        div { class: "font-preview", style: "font-family:{crate::fonts::stack(&value)};",
            span { {crate::i18n::tr("font.sample")} }
            strong { " B" }
            em { " I" }
        }
        if failed { div { class: "font-unavailable", role: "status", {crate::i18n::tr("font.unavailable")} } }
    }
}
