//! Shared vector silhouettes for glass masks and contour highlights.

use dioxus::prelude::*;

const GEAR: &str = "M19.43 12.98c.04-.32.07-.65.07-.98s-.03-.66-.08-.98l2.11-1.65a.5.5 0 0 0 .12-.64l-2-3.46a.5.5 0 0 0-.61-.22l-2.49 1a7.3 7.3 0 0 0-1.69-.98L14.48 2.4A.49.49 0 0 0 14 2h-4a.49.49 0 0 0-.49.4l-.38 2.65c-.61.25-1.17.59-1.69.98l-2.49-1a.49.49 0 0 0-.61.22l-2 3.46a.49.49 0 0 0 .12.64l2.11 1.65c-.04.32-.08.66-.08 1s.03.66.08.98l-2.11 1.65a.5.5 0 0 0-.12.64l2 3.46a.5.5 0 0 0 .61.22l2.49-1c.52.4 1.08.73 1.69.98l.38 2.65A.5.5 0 0 0 10 22h4a.5.5 0 0 0 .49-.4l.38-2.65c.61-.25 1.17-.58 1.69-.98l2.49 1a.5.5 0 0 0 .61-.22l2-3.46a.5.5 0 0 0-.12-.64z M12 8.5a3.5 3.5 0 1 0 0 7a3.5 3.5 0 0 0 0-7z";

/// A glass silhouette with no visible rectangular backing plate.
#[component]
pub(super) fn Icon(gear: bool) -> Element {
    let shape = if gear {
        format!("<path fill-rule='evenodd' d='{GEAR}'/>")
    } else {
        "<rect x='2.5' y='3' width='4.2' height='15.8' rx='1'/><rect x='8.5' y='3' width='4.2' height='15.8' rx='1'/><rect x='15.2' y='3.3' width='4.2' height='15.8' rx='1' transform='rotate(-12 17.3 11.2)'/><rect x='1.5' y='20.5' width='21' height='1.8' rx='.9'/>".to_owned()
    };
    let svg = format!(
        "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 24 24' fill='white'>{shape}</svg>"
    );
    let mask = svg
        .replace('%', "%25")
        .replace('#', "%23")
        .replace('<', "%3C")
        .replace('>', "%3E")
        .replace(' ', "%20")
        .replace('"', "%22");
    rsx! {
        span { class: "welcome-glass-icon", "aria-hidden": "true", style: "--welcome-mask: url(\"data:image/svg+xml,{mask}\");",
            span { class: "welcome-glass-fill" }
            svg { class: "welcome-glass-edge", view_box: "0 0 24 24",
                g { fill: "none", stroke: "rgba(255,255,255,.45)", stroke_width: ".4", stroke_linejoin: "round",
                    if gear { path { d: GEAR, fill_rule: "evenodd" } }
                    else {
                        rect { x: "2.5", y: "3", width: "4.2", height: "15.8", rx: "1" }
                        rect { x: "8.5", y: "3", width: "4.2", height: "15.8", rx: "1" }
                        rect { x: "15.2", y: "3.3", width: "4.2", height: "15.8", rx: "1", transform: "rotate(-12 17.3 11.2)" }
                        rect { x: "1.5", y: "20.5", width: "21", height: "1.8", rx: ".9" }
                    }
                }
            }
        }
    }
}
