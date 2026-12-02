//! A book card on the shelf — the front cover with a caption.

pub(super) mod hold;

use dioxus::prelude::*;

use crate::book_loader;
use crate::library::BookEntry;

/// One book on the shelf: the front cover (or a placeholder) + a caption; a click opens it.
/// `anchor` — a letter for the quick-jump anchor (on the first book of a section).
/// `opened` — the last-open date (the "Read" shelf): between the cover
/// and the shelf board the author is shown, and this date on a separate line.
#[component]
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn BookCard(
    entry: BookEntry,
    anchor: Option<String>,
    on_open: EventHandler<String>,
    on_delete: EventHandler<String>,
    #[props(default)] opened: Option<String>,
    #[props(default)] readonly: bool,
    #[props(default)] deletable: bool,
    #[props(default)] formats: Vec<String>,
    #[props(default)] series_label: Option<String>,
    #[props(default)] cover_error: bool,
    #[props(default)] on_cover_visible: EventHandler<bool>,
    #[props(default)] preview_active: bool,
    #[props(default)] on_cover_size: EventHandler<(f64, f64)>,
) -> Element {
    let remote = crate::library::backend::calibre::is_locator(&entry.path);
    let can_delete = if remote {
        deletable && crate::library::backend::calibre::identity::durable(&entry.path)
    } else {
        !readonly
    };
    let readonly = readonly || remote;
    let path = entry.path.clone();
    let delete_path = path.clone();
    let open_path = path.clone(); // Native cover activation and metadata taps share this identity.
    let pdf_enrich_path = needs_pdf_enrich(&entry).then(|| path.clone());
    let id = anchor.map_or_else(String::new, |l| format!("libL-{l}"));
    let cover_class = if entry.cover_url.is_some() {
        "lib-cover"
    } else {
        "lib-cover lib-cover-empty"
    };
    let cover_style = entry
        .cover_url
        .as_deref()
        .map_or_else(String::new, |u| format!("background-image: url('{u}');"));
    let book_class = if opened.is_some() || readonly {
        "lib-book recent"
    } else {
        "lib-book"
    };
    let author = if entry.authors.is_empty() {
        "—"
    } else {
        entry.authors.as_str()
    };
    // Title without a number — the series volume number goes into a badge circle on the corner
    // of the cover (legible on any theme and over any cover image).
    let cap = entry.title.clone();
    rsx! {
        div {
            class: "{book_class}",
            id: "{id}",
            title: "{cap}",
            role: "group",
            aria_label: "{cap}",
            "data-pdf-enrich": pdf_enrich_path,
            "data-readonly": readonly,
            "data-deletable": can_delete,
            onclick: move |_| on_open.call(path.clone()),
            div { class: "{cover_class}", style: "{cover_style}",
                if readonly {
                    div { style: "position:absolute;inset:0;pointer-events:none", onvisible: move |event| {
                        on_cover_visible.call(event.is_intersecting().unwrap_or(false));
                    } }
                    if preview_active {
                        div { style: "position:absolute;inset:0;pointer-events:none", onresize: move |event| {
                            if let Ok(size) = event.get_border_box_size() { on_cover_size.call((size.width,size.height)); }
                        } }
                    }
                }
                button {
                    class: "lib-open-hit", r#type: "button", aria_label: "{cap}",
                    onclick: move |event| {
                        event.stop_propagation();
                        on_open.call(open_path.clone());
                    },
                }
                // A badge circle with the volume number on the top-left corner of the cover.
                if let Some(label) = series_label {
                    div { class: "lib-badge", "{label}" }
                } else if let Some(n) = entry.series_num {
                    div { class: "lib-badge", "{n}" }
                }
                if can_delete { button {
                    class: "lib-delete-hit", r#type: "button",
                    aria_label: crate::i18n::tr("lib.delete.action"),
                    title: crate::i18n::tr("lib.delete.action"),
                    onclick: move |event| {
                        event.stop_propagation();
                        on_delete.call(delete_path.clone());
                    },
                    span { class: "lib-badge lib-delete-badge",
                        svg { view_box: "0 0 24 24", width: "18", height: "18", "aria-hidden": "true",
                            circle { cx: "12", cy: "12", r: "10", fill: "#d32f25" }
                            rect { x: "5", y: "10", width: "14", height: "4", rx: "0.7", fill: "white" }
                        }
                    }
                } }
                div { class: "lib-cap", "{cap}" }
            }
            if readonly {
                div { class: "lib-meta", style: "white-space:normal",
                    div { class: "lib-meta-author", "{author}" }
                    div { style: "font-size:.72em;opacity:.75;overflow-wrap:anywhere", "{formats.join(\" · \")}" }
                    if cover_error { div { class: "lib-test-err", title: crate::i18n::tr("calibre.cover_failed"), {crate::i18n::tr("calibre.cover_failed")} } }
                }
            }
            if let Some(when) = opened {
                div { class: "lib-meta",
                    div { class: "lib-meta-author", "{author}" }
                    div { class: "lib-meta-date", "{when}" }
                }
            }
        }
    }
}

fn needs_pdf_enrich(entry: &BookEntry) -> bool {
    !entry.pdf_enriched
        && !book_loader::is_remote(&entry.path)
        && entry
            .path
            .rsplit_once('.')
            .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("pdf"))
}
