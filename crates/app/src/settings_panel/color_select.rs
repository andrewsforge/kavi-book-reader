//! Book background color selection.
//!
//! Desktop — the native `input type=color` (the gtk picker is decent).
//! Android/iOS — a custom overlay with a palette of "readable" tones: the
//! `WebView` system dialog (`Select color` with garish squares) is unfit for a reader.

use dioxus::prelude::*;

/// Color selection palette (8 columns × rows of shades): neutral gradations +
/// the full spectrum in three saturations. Covers both muted tones for top-bar/
/// footnote text and saturated accents.
#[cfg(any(target_os = "android", target_os = "ios"))]
const PALETTE: &[&str] = &[
    // neutrals: white → black
    "#ffffff", "#e6e6e6", "#cccccc", "#999999", "#666666", "#404040", "#1a1a1a", "#000000",
    // warm paper/sepia (reading background)
    "#fffdf7", "#fff8e7", "#faf3e0", "#f0e6d2", "#e6d8b5", "#d8c293", "#bfa46a", "#8a6d3b",
    // reds
    "#ffcdd2", "#ef9a9a", "#e57373", "#ef5350", "#e53935", "#c62828", "#b71c1c", "#7f0000",
    // oranges
    "#ffe0b2", "#ffcc80", "#ffb74d", "#ffa726", "#fb8c00", "#f57c00", "#e65100", "#bf360c",
    // yellow-greens
    "#f0f4c3", "#e6ee9c", "#dce775", "#d4e157", "#cddc39", "#afb42b", "#827717", "#4e5300",
    // greens
    "#c8e6c9", "#a5d6a7", "#81c784", "#66bb6a", "#43a047", "#2e7d32", "#1b5e20", "#0d3e10",
    // teal-cyans
    "#b2ebf2", "#80deea", "#4dd0e1", "#26c6da", "#00acc1", "#00838f", "#006064", "#012f33",
    // blues
    "#bbdefb", "#90caf9", "#64b5f6", "#42a5f5", "#1e88e5", "#1565c0", "#0d47a1", "#062a63",
    // purple-pinks
    "#e1bee7", "#ce93d8", "#ba68c8", "#ab47bc", "#8e24aa", "#6a1b9a", "#4a148c", "#2a0a4f",
];

/// A color selection row: label, hex value, and the (platform-specific) control.
#[component]
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn ColorSelect(label: String, value: String, on_pick: EventHandler<String>) -> Element {
    // Desktop: the native color input.
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    let control = rsx! {
        input { r#type: "color", value: "{value}",
            oninput: move |e| on_pick.call(e.value()) }
    };

    // Android/iOS: a round swatch opens the overlay palette (like the font picker).
    #[cfg(any(target_os = "android", target_os = "ios"))]
    let control = {
        let mut open = use_signal(|| false);
        let current = &value;
        rsx! {
            button { class: "color-swatch", style: "background: {current};",
                onclick: move |_| open.set(true) }
            if open() {
                div { class: "picker-shade", onclick: move |_| open.set(false) }
                div { class: "picker-sheet",
                    div { class: "picker-head",
                        span { class: "picker-title", "{label}" }
                        button { class: "picker-close", onclick: move |_| open.set(false), "✕" }
                    }
                    div { class: "color-grid",
                        for hex in PALETTE {
                            button {
                                class: if current.eq_ignore_ascii_case(hex) { "color-cell on" } else { "color-cell" },
                                style: "background: {hex};",
                                onclick: move |_| { on_pick.call((*hex).to_owned()); open.set(false); },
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
            div { class: "set-ctl",
                span { class: "set-val", "{value}" }
                {control}
            }
        }
    }
}
