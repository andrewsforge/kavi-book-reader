//! Library screen: semi-3D shelves, sorts (title/author/folders), letter index.

mod calibre;
pub mod deletion;
pub mod folders;
pub mod formats;
mod frame;
mod position;
pub mod shelf;

pub use calibre::series::Navigation as CalibreSeriesNavigation;

use std::collections::HashSet;

use dioxus::prelude::*;

use crate::i18n::tr;
use crate::library::BookEntry;
use crate::settings::LibrarySort as Sort;
use shelf::BookCard;

/// Book sort key (lowercase, trimmed of edge whitespace).
fn sort_key(entry: &BookEntry, sort: Sort) -> String {
    let raw = match sort {
        Sort::Author if !entry.authors.is_empty() => &entry.authors,
        _ => &entry.title,
    };
    raw.trim().to_lowercase()
}

/// First letter of the key for the letter index; non-letter → "#".
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn first_letter(key: &str) -> String {
    key.chars()
        .next()
        .filter(|c| c.is_alphabetic())
        .map_or_else(|| "#".to_owned(), |c| c.to_uppercase().to_string())
}

/// Shared global alphabet navigation for complete local, SMB and Calibre selections.
#[component]
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn LetterBar(letters: Vec<String>) -> Element {
    rsx! { div { class: "lib-letters",
        for letter in letters {
            button { onclick: move |_| {
                document::eval(&format!("var e=document.getElementById('libL-{letter}'); if(e) e.scrollIntoView({{block:'start',behavior:'smooth'}});"));
            }, "{letter}" }
        }
    } }
}

/// Type caption of a non-local library: `scheme://host` (`None` — local).
fn remote_kind(uri: &str) -> Option<String> {
    if crate::library::backend::calibre::source::Source::parse(uri).is_ok() {
        return Some("Calibre".to_owned());
    }
    let (scheme, rest) = uri.split_once("://")?;
    if scheme == "file" {
        return None;
    }
    let host = rest.split('/').next().unwrap_or(rest);
    Some(format!("{scheme}://{host}"))
}

/// Library tab for the switcher (P-010).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LibTab {
    pub id: u32,
    pub name: String,
    pub uri: String,
    /// The URI scheme is supported by the backend (false — "unavailable", dimmed).
    pub available: bool,
}

/// Library sheet above the current welcome or reading surface.
#[component]
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn LibraryView(
    books: Vec<BookEntry>,
    /// The "Read" shelf: all opened books (no filtering by root).
    recent: Vec<BookEntry>,
    /// Network-scan error of the active library (None — all good).
    error: Option<String>,
    /// Scan progress of the active library: phase (Walk/Metadata/Covers)
    /// and its counter — T-006, P-011 phases.
    progress: Option<crate::library::ScanProgress>,
    /// Libraries for the square switcher (P-010).
    libs: Vec<LibTab>,
    /// The active library (square highlight).
    active: Option<u32>,
    on_switch: EventHandler<u32>,
    scanning: bool,
    refresh_blocked: bool,
    /// A Calibre source excluded from the legacy filesystem scan/completeness contract.
    #[props(default)]
    catalogue_pending: bool,
    /// Current Calibre configuration; authenticated metadata is confined to its mounted view.
    #[props(default)]
    catalogue: Option<crate::settings::LibraryDef>,
    on_delete: EventHandler<String>,
    sort: Sort,
    /// The current folder of the active library's "Folders" mode (per-library,
    /// persisted in library.redb — bug P-011: a foreign library's path lingered).
    folder: String,
    on_folder: EventHandler<String>,
    on_open: EventHandler<String>,
    on_close: EventHandler<()>,
    on_refresh: EventHandler<()>,
    on_sort: EventHandler<Sort>,
) -> Element {
    if let Some(source) = catalogue {
        return rsx! { calibre::View { key: "{source.id}:{source.uri}", source, legacy: sort,
        folder, recent, libs, active, on_switch, on_close, on_refresh,
        on_open, on_delete, refresh_blocked } };
    }
    let cur = sort;
    let view_key = serde_json::to_string(&(active, sort, &folder)).unwrap_or_default();
    let controls = rsx! {
        button { class: if cur == Sort::Title { "seg on" } else { "seg" }, onclick: move |_| on_sort.call(Sort::Title), {tr("lib.sort.title")} }
        button { class: if cur == Sort::Author { "seg on" } else { "seg" }, onclick: move |_| on_sort.call(Sort::Author), {tr("lib.sort.author")} }
        button { class: if cur == Sort::Folders { "seg on" } else { "seg" }, onclick: move |_| on_sort.call(Sort::Folders), {tr("lib.sort.folders")} }
        button { class: if cur == Sort::Recent { "seg on" } else { "seg" }, onclick: move |_| on_sort.call(Sort::Recent), {tr("lib.sort.recent")} }
    };
    rsx! { frame::Frame { controls, libs: libs.clone(), active, view_key, scanning,
        refresh_blocked, error, progress, on_switch, on_close, on_refresh,
        if catalogue_pending && cur != Sort::Recent {
            div { class: "lib-empty", {tr("calibre.folders_pending")} }
        } else if books.is_empty() && scanning {
            div { class: "lib-loading", div { class: "spinner" } div { class: "spinner-text", {tr("lib.scanning")} } }
        } else if cur == Sort::Folders {
            {folders_body(&books, &folder, on_folder, scanning, on_open, on_delete)}
        } else if cur == Sort::Author {
            {authors_body(&books, scanning, on_open, on_delete)}
        } else if cur == Sort::Recent {
            {recents_body(&recent, &libs, scanning, on_open, on_delete)}
        } else {
            {shelves_body(&books, cur, scanning, on_open, on_delete)}
        }
    } }
}
/// Body of the shelves mode (title/author): letter index + shelves with books.
fn shelves_body(
    books: &[BookEntry],
    sort: Sort,
    scanning: bool,
    on_open: EventHandler<String>,
    on_delete: EventHandler<String>,
) -> Element {
    let mut sorted = books.to_vec();
    // Primary key (title/author), then series → volume number → title:
    // volumes of one series go in order, even if scattered (the folder is not a marker).
    sorted.sort_by(|a, b| {
        sort_key(a, sort)
            .cmp(&sort_key(b, sort))
            .then_with(|| a.series.to_lowercase().cmp(&b.series.to_lowercase()))
            .then_with(|| a.series_num.unwrap_or(0).cmp(&b.series_num.unwrap_or(0)))
            .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
    });

    let mut seen = HashSet::new();
    let mut letters: Vec<String> = Vec::new();
    let cards: Vec<(BookEntry, Option<String>)> = sorted
        .into_iter()
        .map(|entry| {
            let letter = first_letter(&sort_key(&entry, sort));
            let anchor = seen.insert(letter.clone()).then(|| {
                letters.push(letter.clone());
                letter
            });
            (entry, anchor)
        })
        .collect();

    rsx! {
        div { class: "lib-body",
            LetterBar { letters }
            div { class: "lib-shelves",
                if cards.is_empty() && !scanning {
                    div { class: "lib-empty", {tr("lib.empty")} }
                }
                for (entry, anchor) in cards {
                    BookCard { key: "{entry.path}", entry, anchor, on_open, on_delete }
                }
            }
        }
    }
}

/// Unix time → "DD-Month-Year HH:MM" in local time, with the month name in the
/// active UI language (looked up via i18n: keys `month.1`..`month.12`).
/// Localized last-open label shared by physical and access-checked Calibre cards.
#[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument)]
pub fn format_opened(unix: u64) -> String {
    use chrono::{Datelike as _, Local, TimeZone as _, Timelike as _};
    let Some(t) = i64::try_from(unix)
        .ok()
        .and_then(|s| Local.timestamp_opt(s, 0).single())
    else {
        return String::new();
    };
    let month = tr(&format!("month.{}", t.month()));
    format!(
        "{:02}-{month}-{} {:02}:{:02}",
        t.day(),
        t.year(),
        t.hour(),
        t.minute()
    )
}

/// Body of the "Read" shelf (P-009): only opened books, most recent
/// first (`last_open` descending, ties — by title); without a letter
/// index, authors, or folders — one continuous history shelf. The list comes
/// from `library::cached_recent()` — WITHOUT filtering by the current library:
/// a book opens from the library it was located in.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn recents_body(
    recent: &[BookEntry],
    libs: &[LibTab],
    scanning: bool,
    on_open: EventHandler<String>,
    on_delete: EventHandler<String>,
) -> Element {
    rsx! {
        div { class: "lib-body",
            div { class: "lib-shelves",
                if recent.is_empty() && !scanning {
                    div { class: "lib-empty", {tr("lib.recent_empty")} }
                }
                for entry in recent.iter().cloned() {
                    if crate::library::backend::calibre::is_locator(&entry.path) {
                        if let Some(lib) = crate::library::backend::calibre::identity::Locator::parse(&entry.path).ok()
                            .and_then(|key| libs.iter().find(|lib| lib.uri == key.source.locator())) {
                            {crate::app::calibre_recent_view(entry, crate::settings::LibraryDef { id: lib.id, uri: lib.uri.clone() })}
                        }
                    } else { BookCard {
                        key: "{entry.path}",
                        readonly: crate::library::backend::calibre::is_locator(&entry.path),
                        opened: Some(format_opened(entry.last_open)),
                        entry,
                        anchor: None,
                        on_open,
                        on_delete,
                    } }
                }
            }
        }
    }
}

/// Body of the "Author" mode: sections by the author's full name — a name header, below
/// it shelves with that author's books (each author starts on a new shelf).
/// The letter index on the left — by the first letters of names, anchors on sections.
fn authors_body(
    books: &[BookEntry],
    scanning: bool,
    on_open: EventHandler<String>,
    on_delete: EventHandler<String>,
) -> Element {
    use std::collections::BTreeMap;

    // Grouping by full name; the key (lowercase, original) sorts
    // sections case-insensitively. Nameless ones go to the end.
    let mut groups: BTreeMap<(bool, String, String), Vec<BookEntry>> = BTreeMap::new();
    for b in books {
        let name = b.authors.trim();
        let (nameless, name) = if name.is_empty() {
            (true, tr("lib.no_author"))
        } else {
            (false, name.to_owned())
        };
        groups
            .entry((nameless, name.to_lowercase(), name))
            .or_default()
            .push(b.clone());
    }

    let mut seen = HashSet::new();
    let mut letters: Vec<String> = Vec::new();
    let sections: Vec<(Option<String>, String, Vec<BookEntry>)> = groups
        .into_iter()
        .map(|((_, key, name), mut items)| {
            // Within an author: series → volume number → title (volumes in order).
            items.sort_by(|a, b| {
                a.series
                    .to_lowercase()
                    .cmp(&b.series.to_lowercase())
                    .then_with(|| a.series_num.unwrap_or(0).cmp(&b.series_num.unwrap_or(0)))
                    .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
            });
            let letter = first_letter(&key);
            let anchor = seen.insert(letter.clone()).then(|| {
                letters.push(letter.clone());
                letter
            });
            (anchor, name, items)
        })
        .collect();

    rsx! {
        div { class: "lib-body",
            LetterBar { letters }
            div { class: "lib-authors",
                if sections.is_empty() && !scanning {
                    div { class: "lib-empty", {tr("lib.empty")} }
                }
                for (anchor, name, items) in sections {
                    section {
                        key: "{name}",
                        id: anchor.map(|l| format!("libL-{l}")),
                        div { class: "lib-author-name", "{name}" }
                        div { class: "lib-shelf-row",
                            for entry in items {
                                BookCard { key: "{entry.path}", entry, anchor: None, on_open, on_delete }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Body of the folders mode: the path with an "up" arrow, card-index drawers for subfolders, below — books of the current folder.
fn folders_body(
    books: &[BookEntry],
    folder: &str,
    on_folder: EventHandler<String>,
    scanning: bool,
    on_open: EventHandler<String>,
    on_delete: EventHandler<String>,
) -> Element {
    let cur = folder.to_owned();
    let (subs, here) = folders::folder_contents(books, &cur);
    let subs_empty = subs.is_empty();
    let up = folders::parent(&cur);
    let crumb = if cur.is_empty() {
        tr("lib.title")
    } else {
        cur.clone()
    };
    let at_root = cur.is_empty();

    rsx! {
        div { class: "lib-folders",
            div { class: "lib-path",
                if let Some(up) = up {
                    button { class: "lib-up", onclick: move |_| on_folder.call(up.clone()), "↑ ", {tr("lib.up")} }
                }
                span { class: "lib-crumb", "{crumb}" }
            }
            if !subs.is_empty() {
                div { class: "lib-drawers",
                    for name in subs {
                        folders::DrawerBox { key: "{name}", name, parent: cur.clone(), on_enter: move |c| on_folder.call(c) }
                    }
                }
            }
            div { class: "lib-shelves",
                if here.is_empty() && subs_empty && at_root && !scanning {
                    div { class: "lib-empty", {tr("lib.empty")} }
                }
                for entry in here {
                    BookCard { key: "{entry.path}", entry, anchor: None, on_open, on_delete }
                }
            }
        }
    }
}
