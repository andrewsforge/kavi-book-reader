//! Calibre-only selector state; physical and SMB modes remain in `LibraryView`.

mod categories;
mod search;
pub(super) mod series;
mod state;

use super::{frame::Frame, LibTab};
use crate::{
    i18n::tr,
    library::{
        backend::calibre::categories::{Cursor, Kind},
        calibre_catalogue::{self, browse::Choice},
        BookEntry,
    },
    settings::{LibraryDef, LibrarySort},
};
use dioxus::prelude::*;
use sha2::{Digest, Sha256};

/// Mount source-specific API controls without assigning `Settings.lib_sort`.
#[component]
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) fn View(
    source: ReadSignal<LibraryDef>,
    legacy: LibrarySort,
    folder: String,
    recent: Vec<BookEntry>,
    libs: Vec<LibTab>,
    active: Option<u32>,
    on_switch: EventHandler<u32>,
    on_close: EventHandler<()>,
    on_refresh: EventHandler<()>,
    on_open: EventHandler<String>,
    on_delete: EventHandler<String>,
    refresh_blocked: bool,
) -> Element {
    let state = state::install(source, legacy, folder);
    let choice = state.current();
    let text = search::install(source);
    let query = use_memo(move || {
        if matches!(state.current(), Some(Choice::Read)) {
            String::new()
        } else {
            text.current()
        }
    });
    let view = use_memo(move || match state.current() {
        Some(Choice::Category(cursor)) => crate::app::calibre_selection::View::Category(cursor),
        Some(Choice::Tags(value)) => crate::app::calibre_selection::View::Folder(value),
        _ => crate::app::calibre_selection::View::Read,
    });
    let selection = crate::app::calibre_selection::install(source, view.into(), query.into());
    let blocked = state.blocked();
    let revision = calibre_catalogue::revision(source().id);
    let position = use_memo(move || {
        state.current().as_ref().map_or_else(String::new, |choice| {
            serde_json::to_vec(choice).map_or_else(
                |_| String::new(),
                |value| format!("{:x}", Sha256::digest(value)),
            )
        })
    });
    let series_owner = use_memo(move || {
        format!(
            "{}:{}:{}",
            source().uri,
            calibre_catalogue::revision(source().id).epoch,
            position()
        )
    });
    let blocked_navigation = use_memo(move || state.blocked());
    let series = series::install(series_owner, blocked_navigation);
    let view_key = format!(
        "calibre:{}:{}:{}:{}:{}:{:x}",
        source().uri,
        revision.epoch,
        revision.refresh,
        position(),
        series.position(),
        Sha256::digest(text.current().as_bytes())
    );
    let controls = rsx! {
        for kind in [Kind::Series, Kind::Authors, Kind::Publisher] {
            button { class: if choice.as_ref().is_some_and(|c| matches!(c, Choice::Category(cursor) if cursor.kind == kind)) { "seg on" } else { "seg" },
                disabled: blocked, onclick: move |_| state.select(Choice::Category(Cursor::root(kind))), {kind.label()} }
        }
        button { class: if matches!(choice, Some(Choice::Tags(_))) { "seg on" } else { "seg" }, disabled: blocked,
            onclick: move |_| state.select(Choice::default()), {tr("calibre.category.tags")} }
        for kind in [Kind::Formats, Kind::Rating] {
            button { class: if choice.as_ref().is_some_and(|c| matches!(c, Choice::Category(cursor) if cursor.kind == kind)) { "seg on" } else { "seg" },
                disabled: blocked, onclick: move |_| state.select(Choice::Category(Cursor::root(kind))), {kind.label()} }
        }
        button { class: if matches!(choice, Some(Choice::Read)) { "seg on" } else { "seg" }, disabled: blocked,
            onclick: move |_| state.select(Choice::Read), {tr("lib.sort.recent")} }
    };
    rsx! { Frame { calibre: true,
        search: rsx! { search::Field { text, disabled: blocked || choice.is_none() } },
        controls, libs: libs.clone(), active, view_key, scanning: false, refresh_blocked,
        error: None, progress: None, on_switch, on_close, on_refresh,
        if let Some(error) = (state.error)().or_else(|| crate::library::calibre_catalogue::browse::last_error(&source().uri)) {
            div { class: "lib-test-err", role: "alert", {if matches!(error, crate::library::backend::calibre::error::Error::Busy | crate::library::backend::calibre::error::Error::Navigation) { error.message() } else { tr("calibre.browse.storage") }},
                button { class: "set-btn", disabled: state.saving(), onclick: move |_| state.retry(), {tr("calibre.retry")} }
            }
        }
        match choice {
            Some(Choice::Category(cursor)) => rsx! { categories::Category { cursor, selection, navigation: state } },
            Some(Choice::Tags(encoded)) => rsx! { super::folders::calibre::Folders { source, encoded, selection, blocked,
                on_folder: move |folder: String| state.select(Choice::Tags(folder)) } },
            Some(Choice::Read) => rsx! { crate::app::calibre_read_search::Body { recent, libs, query: text.current(), on_open, on_delete } },
            None => rsx! { if (state.error)().is_none() { div { class: "lib-loading", role: "status", {tr("common.loading")} } } },
        }
    } }
}
