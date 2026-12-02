//! One staged metadata transaction; ordinary refresh retains the last complete authorized view.

mod deletion;
mod load;
mod search;

use super::display;
use crate::{
    i18n::tr,
    library::{
        backend::calibre::{
            catalogue::{self, Page},
            categories::{Cursor, List},
            error::Error,
            source::Source,
            tags::tree::{Path, Tree},
        },
        calibre_catalogue::{self, Revision},
    },
    settings::LibraryDef,
};
use dioxus::prelude::*;
use std::sync::Arc;

/// Exactly the requested view; transport pagination is internal.
#[derive(Clone, PartialEq, Eq)]
pub enum View {
    Folder(String),
    Category(Cursor),
    /// The local Read shelf does not acquire remote search candidates.
    Read,
}

#[derive(Clone, PartialEq, Eq)]
struct Request {
    source: LibraryDef,
    revision: Revision,
    view: View,
    universe: bool,
}

impl Request {
    fn authorized(&self, other: &Self) -> bool {
        !self.revision.changing
            && !other.revision.changing
            && self.source == other.source
            && self.revision.epoch == other.revision.epoch
    }
}

/// Fully staged tree and demanded books, published together or not at all.
pub struct Snapshot {
    /// Deletions already reflected in this immutable metadata version.
    removed: Vec<String>,
    /// Folder-only tag index, shared across navigation within the same generation.
    pub tree: Option<Arc<Tree>>,
    /// Source-owned normalized folder path.
    pub path: Option<Path>,
    /// Complete API category values and the normalized current selection.
    pub category: Option<(Arc<List>, Cursor)>,
    page: Option<Arc<Page>>,
    display: Option<Arc<display::Display>>,
    universe: Option<Arc<Page>>,
    /// Search-pruned exact counts and branch visibility; absent restores ordinary browsing.
    pub matches: Option<Arc<catalogue::search::Matches>>,
}
impl PartialEq for Snapshot {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}

type Accepted = Option<(Request, Arc<Snapshot>)>;
type Reply = (Request, Result<Arc<Snapshot>, Error>);

/// Reactive selection handles; no reader or history mutation.
#[derive(Clone, Copy, PartialEq)]
pub struct State {
    query: Memo<Request>,
    accepted: Signal<Accepted>,
    acquisition: Resource<Reply>,
    response: Resource<Option<Reply>>,
    search: search::State,
}

fn same_view(old: &Request, now: &Request, snapshot: &Snapshot) -> bool {
    if old.view == now.view {
        return true;
    }
    match (&old.view, &now.view, &snapshot.path) {
        (View::Folder(_), View::Folder(value), Some(path)) => Source::parse(&now.source.uri)
            .and_then(|source| path.encode(&source))
            .is_ok_and(|normalized| normalized == *value),
        (View::Category(_), View::Category(cursor), _) => snapshot
            .category
            .as_ref()
            .is_some_and(|(_, normalized)| normalized == cursor),
        _ => false,
    }
}

/// Install one cancelable transaction and retain only a complete same-account view.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn install(
    source: ReadSignal<LibraryDef>,
    view: ReadSignal<View>,
    text: ReadSignal<String>,
) -> State {
    let mut universe = use_signal(|| false);
    let accepted = use_signal(|| None::<(Request, Arc<Snapshot>)>);
    let mut generation = use_signal(|| (source().uri, calibre_catalogue::revision(source().id)));
    use_effect(move || {
        let now = (source().uri, calibre_catalogue::revision(source().id));
        if *generation.peek() != now {
            generation.set(now);
            universe.set(false);
        }
        let needs_universe = match view() {
            View::Category(cursor) => cursor.value.is_none(),
            View::Folder(value) => {
                let read = accepted.read();
                Source::parse(&source().uri)
                    .ok()
                    .and_then(|source| {
                        let path = Path::decode(&value, &source).ok()?;
                        if path.segments().is_empty() {
                            return Some(true);
                        }
                        read.as_ref()
                            .filter(|(old, _)| old.source.uri == source.locator())
                            .and_then(|(_, snapshot)| snapshot.tree.as_ref())
                            .and_then(|tree| tree.node(&path))
                            .map(|node| node.tag.is_none() || !node.children.is_empty())
                    })
                    .unwrap_or(false)
            }
            View::Read => false,
        };
        let demanded =
            needs_universe && !ebook_engine::search::normalize_literal(&text()).is_empty();
        if *universe.peek() != demanded {
            universe.set(demanded);
        }
    });
    let query = use_memo(move || Request {
        source: source(),
        revision: calibre_catalogue::revision(source().id),
        view: view(),
        universe: universe()
            && generation().0 == source().uri
            && generation().1 == calibre_catalogue::revision(source().id),
    });
    let raw_response = use_resource(move || {
        let owner = query();
        let previous = accepted
            .peek()
            .as_ref()
            .filter(|(old, _)| old.authorized(&owner))
            .cloned(); // Only shared same-account metadata survives ordinary refresh.
        let removed = calibre_catalogue::deletion::before_request(&owner.source, owner.revision);
        async move {
            let previous = match previous {
                Some((old, snapshot)) => match deletion::project(&old, snapshot, &removed).await {
                    Ok(snapshot) => Some((old, snapshot)),
                    Err(error) => return (owner, Err(error)),
                },
                None => None,
            };
            let result = if owner.revision.changing {
                Err(Error::Busy)
            } else if let Some((_, snapshot)) = previous.as_ref().filter(|(old, snapshot)| {
                old.authorized(&owner)
                    && old.revision.refresh == owner.revision.refresh
                    && same_view(old, &owner, snapshot)
                    && (!owner.universe || snapshot.universe.is_some())
            }) {
                // Folder normalization acknowledges the already committed snapshot without a second request.
                Ok(Arc::clone(snapshot))
            } else {
                load::load(&owner, previous.as_ref(), &removed).await
            };
            (owner, result)
        }
    });
    let response = deletion::install(query, raw_response, accepted);
    let search = search::install(query, accepted, text);
    State {
        query,
        accepted,
        acquisition: raw_response,
        response,
        search,
    }
}

impl State {
    /// Last complete snapshot, never data from a previous source/account/view.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn data(self) -> Option<Arc<Snapshot>> {
        if self.search.active() {
            return self.search.data().or_else(|| {
                if self.failed() {
                    self.base()
                } else {
                    self.search.retained().or_else(|| self.base())
                }
            });
        }
        self.base()
    }

    fn failed(self) -> bool {
        let now = (self.query)();
        self.search.failed()
            || self
                .response
                .read()
                .as_ref()
                .and_then(Option::as_ref)
                .is_some_and(|(owner, result)| *owner == now && result.is_err())
            || self
                .acquisition
                .read()
                .as_ref()
                .is_some_and(|(owner, result)| *owner == now && result.is_err())
    }

    /// Report asynchronous presentation work, never a settled retryable failure.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn loading(self) -> bool {
        (self.query)().revision.changing
            || (!self.failed() && (self.base().is_none() || self.pending()))
    }

    /// Hide retained card owners while matching; stale results are never presented as current.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn pending(self) -> bool {
        self.search.active() && self.search.data().is_none() && !self.failed()
    }

    /// Acknowledge normalized navigation from the complete base, even while matching is pending.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn navigation_for(self, requested: &View) -> Option<Arc<Snapshot>> {
        let owner = (self.query)();
        if &owner.view != requested {
            return None;
        }
        self.accepted
            .read()
            .as_ref()
            .filter(|(old, _)| old == &owner)
            .map(|(_, snapshot)| Arc::clone(snapshot))
    }

    fn base(self) -> Option<Arc<Snapshot>> {
        let now = (self.query)();
        self.accepted
            .read()
            .as_ref()
            .filter(|(old, snapshot)| old.authorized(&now) && same_view(old, &now, snapshot))
            .map(|(_, snapshot)| Arc::clone(snapshot))
    }

    /// Present refresh/failure without replacing the complete shelf.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn notice(self) -> Element {
        let now = (self.query)();
        let read = self.acquisition.read();
        let projected = self.response.read();
        let current = projected
            .as_ref()
            .and_then(Option::as_ref)
            .filter(|(owner, _)| *owner == now);
        let failure = read
            .as_ref()
            .filter(|(owner, result)| *owner == now && result.is_err())
            .or_else(|| current.filter(|(_, result)| result.is_err()));
        let id = now.source.id;
        rsx! {
            if now.revision.changing { div { class: "lib-loading", {tr("calibre.error.busy")} } }
            else if let Some((_, Err(error))) = failure {
                div { class: "lib-test-err", role: "alert", style: "padding:12px", {if *error == Error::Missing && matches!(now.view, View::Category(_)) { tr("calibre.category.unavailable") } else { error.message() }}
                    button { class: "set-btn", onclick: move |_| calibre_catalogue::refresh(id), {tr("calibre.retry")} }
                }
            } else if current.is_none() && !self.search.active() {
                div { role: "status", style: "padding:12px", {tr("common.loading")} }
            }
            if !now.revision.changing && failure.is_none() { {self.search.notice()} }
        }
    }
}

/// Render only the accepted demanded membership; no extra queries or book acquisition.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn books(snapshot: &Snapshot, show_empty: bool) -> Element {
    rsx! {
        if let (Some(page), Some(display)) = (&snapshot.page, &snapshot.display) {
            super::display::Body { page: Arc::clone(page), display: Arc::clone(display), show_empty,
                complete: snapshot.matches.as_ref().is_none_or(|matches| matches.complete),
                filtered: snapshot.matches.is_some() }
        }
    }
}
