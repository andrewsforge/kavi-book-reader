//! Text fields with the existing mobile clipboard controls.

#[cfg(any(target_os = "android", target_os = "ios"))]
use super::LONG_TAP_MS;
use crate::i18n::tr;
use dioxus::prelude::*;

/// A single form input with a long-press trigger for the floating selection menu
/// (mimicking the Android system toolbar). `menu` is the section's shared signal
/// (id of the open field, one menu per form), `id` is the field's own identifier.
/// `password` gives `type=password` + a reveal eye.
///
/// Menu behavior: long-press opens it ABOVE the field; the items do NOT close the
/// menu (so the "Select All → Copy" scenario works); it is closed by "shaking it
/// off" — a short tap on any field. The menu opens only on mobile (the desktop
/// webview has a native clipboard).
#[component]
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) fn ClipField(
    value: Signal<String>,
    menu: Signal<Option<u32>>,
    id: u32,
    #[props(default)] field_id: String,
    #[props(default)] placeholder: String,
    #[props(default)] password: bool,
) -> Element {
    let mut value = value;
    // Press generation: up/leave increments it → the deferred timer sees the
    // mismatch and does not open the menu (meaning it was a normal tap, not a long-press).
    let mut press = use_signal(|| 0u64);
    // Reveal the password on tapping the eye: true → input type=text.
    let mut show = use_signal(|| false);
    // Is the menu open over this exact field?
    let open = menu() == Some(id);
    rsx! {
        div { class: "clip-field",
            input {
                id: if field_id.is_empty() { None } else { Some(field_id.as_str()) },
                autocomplete: "off",
                class: if password { "set-field lib-input pass-input" } else { "set-field lib-input" },
                r#type: if password && !show() { "password" } else { "text" },
                placeholder: "{placeholder}",
                value: "{value}",
                oninput: move |e| value.set(e.value()),
                onpointerdown: move |_e: Event<PointerData>| {
                    let g = press() + 1;
                    press.set(g);
                    #[cfg(any(target_os = "android", target_os = "ios"))]
                    {
                        let mut menu = menu;
                        // Shake off an open menu: a short tap (down closes it +
                        // up cancels the timer) will close it; a long-press (hold)
                        // will reopen it via the timer below.
                        if menu.peek().is_some() {
                            menu.set(None);
                        }
                        spawn(async move {
                            tokio::time::sleep(std::time::Duration::from_millis(LONG_TAP_MS)).await;
                            if press() == g {
                                menu.set(Some(id));
                            }
                        });
                    }
                },
                onpointerup: move |_| press.set(press() + 1),
                onpointerleave: move |_| press.set(press() + 1),
            }
            if password {
                button { class: "pass-eye", r#type: "button",
                    onclick: move |_| show.set(!show()),
                    if show() {
                        // Password visible → "hide" icon (a crossed-out eye).
                        svg { class: "pass-eye-ico", view_box: "0 0 24 24", width: "22", height: "22",
                            path { fill: "currentColor", d: "M12 7a5 5 0 0 1 5 5c0 .64-.13 1.26-.36 1.82l2.92 2.92c1.51-1.26 2.7-2.89 3.43-4.74C21.27 7.61 17 4.5 12 4.5c-1.4 0-2.74.25-3.98.7l2.16 2.16C10.74 7.13 11.35 7 12 7zM2 4.27l2.28 2.28.46.46A11.8 11.8 0 0 0 1 12c1.73 4.39 6 7.5 11 7.5 1.55 0 3.03-.3 4.38-.84l.42.42L19.73 22 21 20.73 3.27 3 2 4.27zm5.53 5.53 1.55 1.55c-.05.21-.08.43-.08.65a3 3 0 0 0 3 3c.22 0 .44-.03.65-.08l1.55 1.55c-.67.33-1.41.53-2.2.53a5 5 0 0 1-5-5c0-.79.2-1.53.53-2.2zm4.31-.78 3.15 3.15.02-.16a3 3 0 0 0-3-3l-.16.01z" } }
                    } else {
                        // Password hidden → "show" icon (an open eye).
                        svg { class: "pass-eye-ico", view_box: "0 0 24 24", width: "22", height: "22",
                            path { fill: "currentColor", d: "M12 4.5C7 4.5 2.73 7.61 1 12c1.73 4.39 6 7.5 11 7.5s9.27-3.11 11-7.5c-1.73-4.39-6-7.5-11-7.5zm0 12.5a5 5 0 0 1 0-10 5 5 0 0 1 0 10zm0-8a3 3 0 0 0 0 6 3 3 0 0 0 0-6z" } }
                    }
                }
            }
            // Floating menu ABOVE the field (absolute, centered) — items and order
            // strictly as in the system: Cut, Copy, Paste, Select All. On an empty
            // field — only "Paste". Tapping a menu item does NOT close it (it lives until a tap in the field).
            if open {
                div { class: "clip-menu",
                    if !value().is_empty() {
                        button { class: "clip-item", r#type: "button",
                            onclick: move |_| { crate::screen::clipboard_set(&value()); value.set(String::new()); },
                            {tr("field.cut")} }
                        button { class: "clip-item", r#type: "button",
                            onclick: move |_| crate::screen::clipboard_set(&value()),
                            {tr("field.copy")} }
                    }
                    button { class: "clip-item", r#type: "button",
                        onclick: move |_| value.set(crate::screen::clipboard_get()),
                        {tr("field.paste")} }
                    if !value().is_empty() {
                        // Select All: select the text of the active input (prevent_default
                        // keeps the press from moving focus off the field onto the button).
                        button { class: "clip-item", r#type: "button",
                            onpointerdown: move |e| {
                                e.prevent_default();
                                dioxus::document::eval(
                                    "var el=document.activeElement; if(el&&el.select){el.select();}");
                            },
                            {tr("field.select_all")} }
                    }
                }
            }
        }
    }
}
