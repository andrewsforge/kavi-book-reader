//! Explicit backdrop editing scope shared by PDF and reflow books.

mod picker;

use crate::{
    book_backdrop::{Edit, State},
    i18n::tr,
};
use dioxus::prelude::*;

/// Render only backdrop-scoped controls; unrelated settings remain global.
#[component]
pub(super) fn Backdrop(state: State) -> Element {
    let settings = state.editing();
    let mut gallery_rev = use_signal(|| 0_u32);
    let thumbs = use_memo(move || {
        let revision = gallery_rev();
        // The visible gallery needs its complete ordered thumbnail list.
        let paths = crate::settings::list_backgrounds()
            .into_iter()
            .map(|path| {
                let url = crate::settings::bg_url(&path);
                (path, url)
            })
            .collect::<Vec<_>>();
        (revision, paths)
    });
    let book_scope = state.editing_book();
    let editable = !book_scope || state.ready();
    rsx! {
        div { class: "set-group", {tr("book_backdrop.title")} }
        div { class: "set-card",
            div { class: "set-row",
                span { class: "set-label", {tr("book_backdrop.scope")} }
                div { class: "set-ctl set-seg",
                    button { id: "backdrop-global", class: if book_scope { "seg" } else { "seg on" },
                        onclick: move |_| state.set_scope(false), {tr("book_backdrop.global")} }
                    button { id: "backdrop-book", class: if book_scope { "seg on" } else { "seg" }, disabled: !state.has_book(),
                        onclick: move |_| state.set_scope(true), {tr("book_backdrop.book")} }
                }
            }
            div { class: "backdrop-help", role: "status",
                if state.failed() {
                    {tr("book_backdrop.load_failed")}
                    button { class: "set-btn", onclick: move |_| state.retry(), {tr("book_backdrop.retry")} }
                } else if !editable {
                    {tr("book_backdrop.loading")}
                } else {
                    {tr(if book_scope { "book_backdrop.book_hint" } else { "book_backdrop.global_hint" })}
                }
            }
            if book_scope {
                div { class: "set-row",
                    button { id: "backdrop-inherit", class: "set-btn muted", disabled: !editable,
                        onclick: move |_| state.inherit(), {tr("book_backdrop.inherit")} }
                }
            }
        }
        fieldset { class: "backdrop-controls", disabled: !editable,
            if state.has_import_error() {
                div { class: "backdrop-help", role: "alert", {tr("book_backdrop.import_failed")} }
            }
            div { class: "set-card",
                div { class: "set-row",
                    span { class: "set-label", {tr("settings.book_theme")} }
                    div { class: "set-ctl set-seg",
                        button { id: "backdrop-light", class: if settings.content_dark { "seg" } else { "seg on" },
                            onclick: move |_| state.edit(Edit::Dark(false)), {tr("settings.light")} }
                        button { id: "backdrop-dark", class: if settings.content_dark { "seg on" } else { "seg" },
                            onclick: move |_| state.edit(Edit::Dark(true)), {tr("settings.dark")} }
                    }
                }
                super::ColorSelect { label: tr("settings.color.bg"), value: if settings.content_dark { settings.bg_color_dark.clone() } else { settings.bg_color.clone() },
                    on_pick: move |value| state.edit(Edit::Color(value)) }
            }
            div { class: "bg-gallery",
                for (path, url) in thumbs().1 {
                    {
                        let selected = settings.bg_image.as_deref() == Some(path.as_str());
                        let image = path.clone();
                        let deleted = path.clone();
                        rsx! {
                            div { class: if selected { "bg-thumb on" } else { "bg-thumb" },
                                key: "{path}", style: "background-image:url('{url}');",
                                button { class: "bg-pick", "aria-label": tr("book_backdrop.select_image"), "aria-pressed": selected,
                                    onclick: move |_| state.edit(Edit::Image(Some(image.clone()))) }
                                if !book_scope && !crate::settings::is_builtin_bg(&path) {
                                    button { class: "bg-del", "aria-label": tr("book_backdrop.delete_image"), onclick: move |_| {
                                        crate::settings::delete_background(&deleted);
                                        if state.editing().bg_image.as_deref() == Some(deleted.as_str()) {
                                            state.edit(Edit::Image(None));
                                        }
                                        gallery_rev.set(gallery_rev()+1);
                                    }, "✕" }
                                }
                            }
                        }
                    }
                }
            }
            div { class: "set-card",
                div { class: "set-row",
                    span { class: "set-label", {tr("settings.bg_image")} }
                    div { class: "set-ctl",
                        {picker::add_button(state, gallery_rev)}
                        button { id: "backdrop-no-image", class: "set-btn muted",
                            onclick: move |_| state.edit(Edit::Image(None)), {tr("settings.no_image")} }
                    }
                }
            }
        }
    }
}
