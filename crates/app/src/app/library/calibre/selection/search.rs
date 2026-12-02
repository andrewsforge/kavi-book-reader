//! Source/view/query-owned search publication; the base resource never depends on text edits.

use super::{display, same_view, Accepted, Request, Snapshot};
use crate::library::backend::calibre::catalogue::search::{self as matching, Scope};
use crate::{
    i18n::tr,
    library::backend::calibre::{
        catalogue::{Filter, Page},
        categories,
        error::Error,
        source::Source,
        tags::tree::Path,
    },
};
use dioxus::prelude::*;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tokio::sync::Semaphore;

static MEMBERSHIP_WORK: Semaphore = Semaphore::const_new(2);
struct MembershipOwner(Arc<AtomicBool>);
impl Drop for MembershipOwner {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Relaxed);
    }
}

#[derive(Clone, PartialEq)]
struct Input {
    owner: Request,
    base: Option<Arc<Snapshot>>,
    text: String,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct State {
    input: Memo<Input>,
    response: Resource<(Input, Result<Arc<Snapshot>, Error>)>,
    accepted: Signal<Option<(Input, Arc<Snapshot>)>>,
}

pub(super) fn install(
    owner: Memo<Request>,
    accepted: Signal<Accepted>,
    text: ReadSignal<String>,
) -> State {
    let input = use_memo(move || {
        let now = owner();
        let base = accepted
            .read()
            .as_ref()
            .filter(|(old, snapshot)| {
                old.authorized(&now)
                    && old.revision.refresh == now.revision.refresh
                    && same_view(old, &now, snapshot)
            })
            .map(|(_, snapshot)| Arc::clone(snapshot));
        Input {
            owner: now,
            base,
            text: ebook_engine::search::normalize_literal(&text()),
        }
    });
    let response = use_resource(move || {
        let captured = input();
        async move {
            let result = if captured.text.is_empty() {
                Err(Error::SourceChanged)
            } else if let Some(base) = &captured.base {
                refine(Arc::clone(base), &captured.text).await
            } else {
                Err(Error::Busy)
            };
            (captured, result)
        }
    });
    let mut accepted = use_signal(|| None::<(Input, Arc<Snapshot>)>);
    use_effect(move || {
        let now = input();
        if let Some((captured, Ok(snapshot))) = response
            .read()
            .as_ref()
            .filter(|(captured, _)| *captured == now && !captured.owner.revision.changing)
        {
            accepted.set(Some((captured.clone(), Arc::clone(snapshot))));
        }
        if accepted
            .peek()
            .as_ref()
            .is_some_and(|(old, _)| !old.owner.authorized(&now.owner))
        {
            accepted.set(None);
        }
    });
    State {
        input,
        response,
        accepted,
    }
}

impl State {
    pub(super) fn active(self) -> bool {
        !(self.input)().text.is_empty()
    }
    pub(super) fn data(self) -> Option<Arc<Snapshot>> {
        let now = (self.input)();
        self.accepted
            .read()
            .as_ref()
            .filter(|(input, snapshot)| {
                input.owner.authorized(&now.owner)
                    && input.owner.revision.refresh == now.owner.revision.refresh
                    && input.text == now.text
                    && input.base == now.base
                    && same_view(&input.owner, &now.owner, snapshot)
            })
            .map(|(_, snapshot)| Arc::clone(snapshot))
    }
    pub(super) fn failed(self) -> bool {
        let now = (self.input)();
        self.response
            .read()
            .as_ref()
            .is_some_and(|(input, result)| {
                *input == now && matches!(result, Err(error) if *error != Error::Busy)
            })
    }
    pub(super) fn retained(self) -> Option<Arc<Snapshot>> {
        let now = (self.input)();
        self.accepted
            .read()
            .as_ref()
            .filter(|(input, snapshot)| {
                input.owner.authorized(&now.owner)
                    && input.owner.revision.refresh == now.owner.revision.refresh
                    && input.base == now.base
                    && same_view(&input.owner, &now.owner, snapshot)
            })
            .map(|(_, snapshot)| Arc::clone(snapshot))
    }
    pub(super) fn notice(self) -> Element {
        if !self.active() {
            return rsx! {};
        }
        let now = (self.input)();
        let read = self.response.read();
        let result = read.as_ref().filter(|(input, _)| *input == now);
        rsx! {
            if result.is_none() || matches!(result, Some((_, Err(Error::Busy)))) {
                div { role: "status", class: "lib-search-status", {tr("common.loading")} }
            } else if let Some((_, Err(error))) = result {
                div { role: "alert", class: "lib-test-err", {error.message()} }
            } else if let Some((_, Ok(data))) = result {
                if let Some(matches) = &data.matches {
                    if !matches.complete { div { role: "status", class: "lib-search-status", {tr("calibre.search.incomplete")} } }
                    else if matches.matched == 0 { div { role: "status", class: "lib-search-status", {tr("calibre.search.empty")} } }
                }
            }
        }
    }
}

async fn refine(base: Arc<Snapshot>, text: &str) -> Result<Arc<Snapshot>, Error> {
    let (page, scope, kind) = if let Some((_, cursor)) = &base.category {
        if cursor.value.is_some() {
            (
                base.page.as_ref(),
                Scope::Exact,
                display::Kind::category(cursor.kind),
            )
        } else {
            (
                base.universe.as_ref(),
                Scope::Category {
                    kind: cursor.kind,
                    path: cursor.path.clone(),
                },
                display::Kind::Server,
            )
        }
    } else {
        let path = base.path.as_ref().ok_or(Error::Busy)?;
        let leaf = base
            .tree
            .as_ref()
            .and_then(|tree| tree.node(path))
            .is_some_and(|node| node.children.is_empty() && node.tag.is_some());
        if leaf {
            (base.page.as_ref(), Scope::Exact, display::Kind::Folder)
        } else if path.segments().is_empty() || base.page.is_none() {
            (
                base.universe.as_ref(),
                Scope::Tag(path.clone()),
                display::Kind::Folder,
            )
        } else {
            // A tag with descendants searches both its own direct shelf and those branches.
            (
                base.universe.as_ref(),
                Scope::Tag(path.clone()),
                display::Kind::Folder,
            )
        }
    };
    let page = page.ok_or(Error::Busy)?;
    let retained = base.universe.as_ref().or(base.page.as_ref()).map_or_else(
        || page.retained_with(page),
        |other| page.retained_with(other),
    );
    let matches = matching::find(Arc::clone(page), scope, text, retained).await?;
    let direct = base.path.as_ref().map_or_else(
        || matches.records.clone(),
        |path| {
            let mut direct = Vec::with_capacity(matches.records.len());
            for record in &matches.records {
                if (path.segments().is_empty() && record.tags.is_empty())
                    || record
                        .tags
                        .iter()
                        .any(|tag| Path::from_tag(tag).is_ok_and(|tag| &tag == path))
                {
                    direct.push(Arc::clone(record));
                }
            }
            direct
        },
    );
    let page = page.selection(direct);
    let projection = display::prepare(Arc::clone(&page), kind).await?;
    Ok(Arc::new(Snapshot {
        removed: base.removed.clone(),
        tree: base.tree.clone(),
        path: base.path.clone(),
        category: base.category.clone(),
        page: Some(page),
        display: Some(projection),
        universe: base.universe.clone(),
        matches: Some(matches),
    }))
}

pub(super) async fn membership(
    page: Arc<Page>,
    filter: Filter,
    source: Source,
) -> Result<Arc<Page>, Error> {
    let permit = MEMBERSHIP_WORK
        .acquire()
        .await
        .map_err(|_| Error::SourceChanged)?;
    let owner = MembershipOwner(Arc::new(AtomicBool::new(true)));
    let current = Arc::clone(&owner.0);
    let filter = match filter {
        Filter::Tag { name, url } => Filter::Tag {
            name,
            url: page.session.resolve(&url)?.to_string(),
        },
        value => value,
    };
    let format = match &filter {
        Filter::Category {
            kind: categories::Kind::Formats,
            url,
        } => Some(categories::special::Format::from_route(&source, url)?),
        _ => None,
    };
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        let mut records = Vec::with_capacity(page.records.len().min(256));
        for record in &page.records {
            if !current.load(Ordering::Relaxed) {
                return Err(Error::SourceChanged);
            }
            let included = match &filter {
                Filter::All => true,
                Filter::Untagged => record.tags.is_empty(),
                Filter::Tag { name, url } => {
                    record.tags.contains(name)
                        && record
                            .search
                            .members
                            .iter()
                            .any(|member| member.url == *url)
                }
                Filter::Category {
                    kind: categories::Kind::Formats,
                    ..
                } => record.formats.iter().any(|item| {
                    format
                        .as_ref()
                        .is_some_and(|format| format.matches(&item.name))
                }),
                Filter::Category {
                    kind: categories::Kind::Rating,
                    ..
                } => return Err(Error::Compatibility),
                Filter::Category { url, .. } => record
                    .search
                    .members
                    .iter()
                    .any(|member| member.url == *url),
                Filter::Rating(score) => record.rating == Some(*score),
                Filter::RatingGroup(score) => record
                    .rating
                    .is_some_and(|rating| rating.same_bucket(*score)),
            };
            if included {
                records.push(Arc::clone(record));
            }
        }
        Ok(page.selection(records))
    })
    .await
    .map_err(|_| Error::Compatibility)?
}
