//! "By folders" mode: the contents of the current folder and a card-index drawer for a subfolder.

pub mod calibre;

use std::collections::BTreeSet;

use dioxus::prelude::*;

use crate::library::BookEntry;

/// Lay out the books for the current folder `cur` (a relative path from the root):
/// names of the immediate subfolders and the books located directly in `cur`.
#[must_use]
pub fn folder_contents(books: &[BookEntry], cur: &str) -> (Vec<String>, Vec<BookEntry>) {
    let prefix = if cur.is_empty() {
        String::new()
    } else {
        format!("{cur}/")
    };
    let mut subs = BTreeSet::new();
    let mut here = Vec::new();
    for book in books {
        if book.folder == cur {
            here.push(book.clone());
        } else if let Some(rest) = book.folder.strip_prefix(&prefix) {
            if let Some(seg) = rest.split('/').next() {
                if !seg.is_empty() {
                    subs.insert(seg.to_owned());
                }
            }
        }
    }
    // Books in the folder: series → volume number → title (a folder may be a jumble
    // of different things — series volumes line up in order by metadata).
    here.sort_by(|a, b| {
        a.series
            .to_lowercase()
            .cmp(&b.series.to_lowercase())
            .then_with(|| a.series_num.unwrap_or(0).cmp(&b.series_num.unwrap_or(0)))
            .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
    });
    (subs.into_iter().collect(), here)
}

/// The parent folder (or `None` if already at the library root).
#[must_use]
pub fn parent(cur: &str) -> Option<String> {
    if cur.is_empty() {
        None
    } else {
        Some(
            cur.rsplit_once('/')
                .map_or(String::new(), |(p, _)| p.to_owned()),
        )
    }
}

/// A card-index drawer — a subfolder: a label plate with the name and a handle; a click enters it.
#[component]
pub fn DrawerBox(name: String, parent: String, on_enter: EventHandler<String>) -> Element {
    let child = if parent.is_empty() {
        name.clone()
    } else {
        format!("{parent}/{name}")
    };
    rsx! {
        button { class: "lib-drawer", onclick: move |_| on_enter.call(child.clone()),
            div { class: "lib-drawer-label", span { "{name}" } }
            div { class: "lib-drawer-knob" }
        }
    }
}
