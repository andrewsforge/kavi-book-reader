//! One retained media surface for welcome and actual reader preparation.

mod gesture;
mod icons;
pub mod resume;
pub mod video;

use crate::{i18n::tr, settings};
use dioxus::prelude::*;

/// Embedded image revealed only beneath the moving welcome artwork.
pub const PULL_BACKGROUND: &[u8] = include_bytes!("../../../pics/bgbook004.png");
/// Local asset URL for the welcome pull background, outside the settings gallery.
pub const PULL_BACKGROUND_URL: &str = "/kavi-bg/welcome-pull";
/// Owner-supplied transparent title artwork, recolored by the welcome CSS mask.
pub const BANNER: &[u8] = include_bytes!("../../../pics/banner.png");
/// Local asset URL shared by the welcome and page-readiness covers.
pub const BANNER_URL: &str = "/kavi-bg/welcome-banner";

/// Shared local artwork variables for both welcome and the existing page-readiness cover.
#[must_use]
#[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument)]
pub fn background_css() -> String {
    let land = settings::bg_url(settings::WELCOME_BG_LAND_PATH);
    let portrait = settings::bg_url(settings::WELCOME_BG_PORT_PATH);
    format!(":root{{--welcome-land:url('{land}');--welcome-port:url('{portrait}');}}")
}

/// Retain one media node across welcome, opening and page readiness.
/// Only the active welcome exposes navigation; preparation uses its existing
/// readiness markers without making book work wait for video playback.
#[component]
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn Welcome(
    active: bool,
    loading: Option<(String, String)>,
    error: Option<String>,
    resume_error: bool,
    blocked: bool,
    on_settings: EventHandler<()>,
    on_library: EventHandler<()>,
    on_resume: EventHandler<()>,
    on_dismiss: EventHandler<()>,
) -> Element {
    let owner = gesture::use_owner();
    let disabled = !active || blocked || loading.is_some();
    let land = settings::bg_url(settings::WELCOME_BG_LAND_PATH);
    let portrait = settings::bg_url(settings::WELCOME_BG_PORT_PATH);
    rsx! {
        div {
            class: "welcome", "data-welcome-owner": owner, "data-gesture-disabled": "{disabled}",
            "data-welcome-active": "{active}", "data-media-blocked": "{blocked}",
            style: "--wbg-land: url('{land}'); --wbg-port: url('{portrait}');",
            onmounted: move |_| gesture::mount(owner, on_resume),
            img { class: "welcome-underlay", src: PULL_BACKGROUND_URL, alt: "", draggable: "false", "aria-hidden": "true" }
            div { class: "welcome-gesture", "aria-hidden": "true" }
            div { class: "welcome-artwork",
                img { class: "welcome-media welcome-poster", src: video::POSTER_URL,
                    alt: "", draggable: "false", "aria-hidden": "true" }
                video { class: "welcome-media welcome-video", "data-source": video::VIDEO_URL,
                    muted: true, r#loop: true, playsinline: true, preload: "none",
                    "aria-hidden": "true", tabindex: "-1", "disablepictureinpicture": "" }
                div { class: "welcome-title", role: "img", "aria-label": "KAVI BOOK READER" }
                button {
                    class: "welcome-control welcome-settings",
                    title: tr("menu.settings"), "aria-label": tr("menu.settings"),
                    disabled: blocked,
                    onclick: move |_| on_settings.call(()),
                    icons::Icon { gear: true }
                }
                button {
                    class: "welcome-control welcome-library",
                    title: tr("menu.libraries"), "aria-label": tr("menu.libraries"),
                    disabled: blocked,
                    onclick: move |_| on_library.call(()),
                    icons::Icon { gear: false }
                }
            }
            div { class: "welcome-readiness", "aria-hidden": "true",
                div { class: "welcome-spinner" }
            }
            // Only this empty child is managed by the existing JS error/retry owner.
            div { id: "kavi-warm" }
            if let Some((title, author)) = loading {
                div { class: "welcome-center",
                    div { class: "welcome-spinner" }
                    div { class: "welcome-load-label", {tr("welcome.loading")} }
                    div { class: "welcome-load-book", if author.is_empty() { "{title}" } else { "{author} — {title}" } }
                }
            } else if let Some(message) = error {
                div { class: "welcome-error",
                    div { class: "welcome-err-icon", "⚠" }
                    div { class: "welcome-load-label", {tr(if resume_error { "welcome.resume_unavailable" } else { "welcome.error" })} }
                    div { class: "welcome-load-book", "{message}" }
                    if resume_error {
                        div { class: "welcome-resume-help",
                            button { class: "welcome-error-link", onclick: move |_| on_library.call(()), {tr("welcome.resume_library")} }
                            {tr("welcome.resume_choose")}
                        }
                    }
                    button { class: "welcome-ok", onclick: move |_| on_dismiss.call(()), {tr("welcome.ok")} }
                }
            }
        }
    }
}
