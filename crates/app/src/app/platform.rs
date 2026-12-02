//! Platform input, storage access, screen state and brightness hooks.

use dioxus::prelude::*;

#[cfg(all(debug_assertions, feature = "trace_logs"))]
use crate::viewport_probe;
use crate::{gestures, image_preview, screen, settings, status_bar};

/// Platform values consumed by the root surface.
#[derive(Clone, Copy)]
pub(super) struct State {
    pub overlay_alpha: Memo<f32>,
    #[cfg(target_os = "android")]
    pub files_access: Signal<bool>,
}

/// Install platform hooks unconditionally in the existing App scope.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) fn install(cfg: Signal<settings::Settings>) -> State {
    #[cfg(target_os = "android")]
    let mut files_access = use_signal(crate::storage::has_all_files_access);
    #[cfg(target_os = "android")]
    use_effect(move || {
        if !files_access() {
            spawn(async move {
                loop {
                    tokio::time::sleep(std::time::Duration::from_millis(1200)).await;
                    if crate::storage::has_all_files_access() {
                        files_access.set(true);
                        break;
                    }
                }
            });
        }
    });

    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    use_effect(|| {
        document::eval(gestures::GESTURES_JS);
    });
    image_preview::use_image_preview(cfg);
    use_effect(|| {
        document::eval(gestures::CENTER_TAP_JS);
    });
    use_effect(|| {
        document::eval(status_bar::STATUS_JS);
    });
    #[cfg(all(debug_assertions, feature = "trace_logs"))]
    use_effect(|| {
        spawn(async {
            viewport_probe::run().await;
        });
    });

    #[cfg(any(target_os = "android", target_os = "ios"))]
    use_screen_timeout(cfg);
    #[cfg(any(target_os = "android", target_os = "ios"))]
    {
        let level = use_memo(move || cfg().brightness);
        use_effect(move || {
            let (hw, _) = screen::brightness_split(level());
            screen::set_brightness(hw);
        });
    }
    let overlay_alpha = use_memo(move || screen::brightness_split(cfg().brightness).1);
    State {
        overlay_alpha,
        #[cfg(target_os = "android")]
        files_access,
    }
}

/// Install the existing mobile input/idle timer in its original App hook scope.
#[cfg(any(target_os = "android", target_os = "ios"))]
fn use_screen_timeout(cfg: Signal<settings::Settings>) {
    let mut cfg = cfg;
    // Only a timeout change replaces the input channel and timer.
    let timeout_min = use_memo(move || cfg().screen_timeout);
    let mut run_id = use_signal(|| 0u64);
    use_effect(move || {
        let minutes = u64::from(timeout_min().max(1));
        let id = *run_id.peek() + 1;
        run_id.set(id);
        spawn(async move {
            let start_bri = cfg.peek().brightness;
            let mut eval = document::eval(&screen::input_js(start_bri));
            let idle = std::time::Duration::from_secs(minutes * 60);
            let mut awake = true;
            screen::keep_on(true);
            loop {
                if *run_id.peek() != id {
                    if awake {
                        screen::keep_on(false);
                    }
                    break;
                }
                match tokio::time::timeout(idle, eval.recv::<String>()).await {
                    Ok(Ok(msg)) => {
                        if let Some(n) = msg.strip_prefix("b:") {
                            if let Ok(lvl) = n.parse::<u8>() {
                                cfg.with_mut(|c| {
                                    c.brightness = lvl.min(100);
                                    c.brightness_manual = true;
                                });
                            }
                        }
                        if !awake {
                            screen::keep_on(true);
                            awake = true;
                        }
                    }
                    // Without reconnection, keep-screen-on stops working after the first sleep.
                    Ok(Err(_)) => {
                        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
                        eval = document::eval(&screen::input_js(cfg.peek().brightness));
                        if !awake {
                            screen::keep_on(true);
                            awake = true;
                        }
                    }
                    Err(_) => {
                        if awake {
                            screen::keep_on(false);
                            awake = false;
                        }
                    }
                }
            }
        });
    });
}

/// Drain accepted history asynchronously before a normal desktop window close.
#[cfg(not(any(target_os = "android", target_os = "ios")))]
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) fn history_close() {
    use dioxus::desktop::tao::event::Event;
    use dioxus::desktop::{use_window, use_wry_event_handler, WindowCloseBehaviour, WindowEvent};

    let window = use_window();
    let mut closing = use_signal(|| false);
    use_wry_event_handler(move |event, _| {
        if let Event::WindowEvent {
            window_id,
            event: WindowEvent::CloseRequested,
            ..
        } = event
        {
            if *window_id == window.id() && !*closing.peek() {
                closing.set(true);
                window.set_close_behavior(WindowCloseBehaviour::WindowHides);
                let window = window.clone();
                spawn(async move {
                    crate::history::writer::shutdown().await;
                    window.set_close_behavior(WindowCloseBehaviour::WindowCloses);
                    window.close();
                });
            }
        }
    });
}

/// Render only the Android storage gate; this helper installs no hooks.
#[cfg(target_os = "android")]
#[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument)]
pub(super) fn access_gate() -> Element {
    rsx! {
        style { {crate::styles::CSS} }
        div { class: "access-gate",
            div { class: "access-gate-card",
                div { class: "access-gate-title", {crate::i18n::tr("access.title")} }
                div { class: "access-gate-body", {crate::i18n::tr("access.body")} }
                button {
                    class: "access-gate-btn",
                    onclick: move |_| crate::storage::request_all_files_access(),
                    {crate::i18n::tr("access.grant")}
                }
            }
        }
    }
}
