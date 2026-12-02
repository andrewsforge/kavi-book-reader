//! Mounted global Read search: settled permissions first, cached literal matching second.

mod gate;
mod matching;

use crate::{
    i18n::tr,
    library::{calibre_catalogue, BookEntry},
    library_view::{shelf::BookCard, LibTab},
    settings::LibraryDef,
};
use dioxus::prelude::*;
use gate::{Owner, Snapshot};
use std::sync::Arc;

/// Keep empty Read unchanged; only a nonempty query demands all-candidate authorization.
#[component]
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn Body(
    recent: ReadSignal<Vec<BookEntry>>,
    libs: ReadSignal<Vec<LibTab>>,
    query: ReadSignal<String>,
    on_open: EventHandler<String>,
    on_delete: EventHandler<String>,
) -> Element {
    let mut retry = use_signal(|| 0_u64);
    let cards = use_memo(move || Arc::new(recent()));
    let stable_owner = use_hook(|| std::rc::Rc::new(std::cell::RefCell::new(None::<Owner>)));
    let owner = use_memo(move || {
        let now = Owner {
            cards: cards(),
            retry: retry(),
            sources: libs()
                .into_iter()
                .filter(|lib| crate::library::backend::calibre::is_locator(&lib.uri))
                .map(|lib| {
                    (
                        LibraryDef {
                            id: lib.id,
                            uri: lib.uri,
                        },
                        calibre_catalogue::revision(lib.id),
                    )
                })
                .collect(),
        };
        let mut previous = stable_owner.borrow_mut();
        if let Some(old) = previous.as_ref().filter(|old| old.deletion_only(&now)) {
            return old.clone();
        }
        *previous = Some(now.clone());
        now
    });
    let normalized = use_memo(move || ebook_engine::search::normalize_literal(&query()));
    let wanted = use_memo(move || !normalized().is_empty());
    let mut accepted = use_signal(|| None::<(Owner, Arc<Snapshot>)>);
    let gate = use_resource(move || {
        let owner = owner();
        let wanted = wanted();
        let previous = accepted
            .peek()
            .as_ref()
            .filter(|(old, _)| *old == owner)
            .map(|(_, data)| Arc::clone(data));
        async move {
            let result = if !wanted {
                None
            } else if let Some(previous) = previous {
                Some(Ok(previous))
            } else {
                Some(gate::load(&owner).await)
            };
            (owner, result)
        }
    });
    use_effect(move || {
        let now = owner();
        if accepted.peek().as_ref().is_some_and(|(old, _)| *old != now) {
            accepted.set(None);
        }
        if let Some((captured, Some(Ok(snapshot)))) = gate.read().as_ref() {
            if *captured == now
                && now.current()
                && accepted.peek().as_ref().is_none_or(|(old, _)| *old != now)
            {
                // Captured account/source revisions are checked before addressed enrichment.
                for row in &snapshot.rows {
                    if let Some((_, verified)) = &row.permission {
                        crate::history::writer::save_calibre_search(
                            &row.card.path,
                            Arc::clone(&verified.cached),
                        );
                    }
                }
                accepted.set(Some((now, Arc::clone(snapshot))));
            }
        }
    });
    let ready = use_memo(move || {
        let now = owner();
        let removed = calibre_catalogue::deletion::snapshot();
        let current = accepted
            .read()
            .as_ref()
            .filter(|(old, _)| *old == now && now.current())
            .map(|(_, snapshot)| Arc::clone(snapshot));
        current.map(|snapshot| {
            if !snapshot
                .rows
                .iter()
                .any(|row| removed.contains_key(&row.card.path))
            {
                return snapshot;
            }
            Arc::new(Snapshot {
                operation: snapshot.operation,
                rows: snapshot
                    .rows
                    .iter()
                    .filter(|row| !removed.contains_key(&row.card.path))
                    .cloned()
                    .collect(),
            })
        })
    });
    let matches = use_resource(move || {
        let snapshot = ready();
        let query = normalized();
        async move {
            let result = match snapshot.as_ref().filter(|_| !query.is_empty()) {
                Some(snapshot) => Some(matching::find(Arc::clone(snapshot), query.clone()).await),
                None => None,
            };
            (snapshot, query, result)
        }
    });
    if !wanted() {
        return crate::library_view::recents_body(&recent(), &libs(), false, on_open, on_delete);
    }
    let now = owner();
    let read = gate.read();
    if let Some((_, Some(Err(error)))) = read.as_ref().filter(|(old, _)| *old == now) {
        if *error == crate::library::backend::calibre::error::Error::Busy {
            return rsx! { div { class: "lib-body", role: "status", "data-read-access": "pending", {tr("calibre.access_check")} } };
        }
        return rsx! { div { class: "lib-body", "data-read-access": "error", div { class: "lib-test-err", role: "alert", {error.message()}
        button { class: "set-btn", onclick: move |_| retry.set(retry()+1), {tr("calibre.retry")} } } } };
    }
    let current = ready();
    let result = matches.read();
    let output = result
        .as_ref()
        .filter(|(snapshot, query, _)| *snapshot == current && *query == normalized())
        .and_then(|(_, _, result)| result.as_ref());
    match (current.as_ref(), output) {
        (Some(snapshot), Some(Ok(output))) => rsx! {
            div { class: "lib-body", style: "flex-direction:column", "data-read-access": "settled",
                if !output.complete { div { class: "lib-search-status", role: "status", {tr("calibre.search.incomplete")} } }
                else if output.indices.is_empty() { div { class: "lib-empty", {tr("calibre.search.empty")} } }
                div { class: "lib-shelves",
                    for index in &output.indices {
                        { let row = &snapshot.rows[*index];
                          rsx! {
                            if let Some((source, verified)) = &row.permission {
                                super::Card { key: "{snapshot.operation}:{row.card.path}", entry: row.card.clone(), source: source.clone(), authorized: Arc::clone(verified) }
                            } else {
                                BookCard { key: "{row.card.path}", entry: row.card.clone(), anchor: None,
                                    opened: Some(crate::library_view::format_opened(row.card.last_open)), on_open, on_delete }
                            }
                          }
                        }
                    }
                }
            }
        },
        (_, Some(Err(error))) => {
            rsx! { div { class: "lib-body", "data-read-access": "error", role: "alert", {error.message()} } }
        }
        _ => {
            rsx! { div { class: "lib-body", role: "status", "data-read-access": "pending", {tr("calibre.access_check")} } }
        }
    }
}
