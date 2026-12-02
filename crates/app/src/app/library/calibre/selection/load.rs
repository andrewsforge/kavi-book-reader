//! Existing browse transactions and generation-owned candidate acquisition.

use super::{display, same_view, search, Request, Snapshot, View};
use crate::library::backend::calibre::{
    catalogue::{self, Filter, Page, Sort},
    categories::{self, Cursor},
    error::Error,
    source::Source,
    tags::{self, tree::Path},
};
use std::sync::Arc;

pub(super) async fn load(
    owner: &Request,
    previous: Option<&(Request, Arc<Snapshot>)>,
    removed: &[String],
) -> Result<Arc<Snapshot>, Error> {
    if matches!(owner.view, View::Read) {
        return Ok(Arc::new(Snapshot {
            removed: removed.to_vec(),
            tree: None,
            path: None,
            category: None,
            page: None,
            display: None,
            universe: previous
                .filter(|(old, _)| {
                    old.authorized(owner) && old.revision.refresh == owner.revision.refresh
                })
                .and_then(|(_, snapshot)| snapshot.universe.clone()),
            matches: None,
        }));
    }
    let source = Source::parse(&owner.source.uri)?;
    let universe = if let Some(page) = previous
        .filter(|(old, _)| old.authorized(owner) && old.revision.refresh == owner.revision.refresh)
        .and_then(|(_, snapshot)| snapshot.universe.as_ref())
    {
        Some(Arc::clone(page))
    } else if owner.universe {
        let page = catalogue::load_all(&source, owner.source.id, Sort::Title, &Filter::All).await?;
        if page.unavailable != 0 {
            return Err(Error::Compatibility);
        }
        Some(page)
    } else {
        None
    };
    if let View::Category(cursor) = &owner.view {
        return load_category(owner, cursor, &source, previous, universe, removed).await;
    }
    let (tree, path, filter, sort, kind) = match &owner.view {
        View::Folder(value) => {
            let tree = if let Some(tree) = previous
                .filter(|(old, _)| {
                    old.authorized(owner) && old.revision.refresh == owner.revision.refresh
                })
                .and_then(|(_, snapshot)| snapshot.tree.as_ref())
            {
                Arc::clone(tree)
            } else {
                tags::load(&source).await?
            };
            let mut path = Path::decode(value, &source).unwrap_or_default();
            while tree.node(&path).is_none() {
                path = path.parent().unwrap_or_default();
            }
            let node = tree.node(&path).ok_or(Error::Compatibility)?;
            let filter = if path.segments().is_empty() {
                Some(Filter::Untagged)
            } else {
                node.tag
                    .as_ref()
                    .zip(node.url.as_ref())
                    .map(|(name, url)| Filter::Tag {
                        name: name.clone(),
                        url: url.clone(),
                    })
            };
            (
                Some(tree),
                Some(path),
                filter,
                Sort::Title,
                display::Kind::Folder,
            )
        }
        View::Category(_) | View::Read => return Err(Error::Compatibility),
    };
    let (page, display) = if let Some(filter) = filter {
        let page = membership(owner, &source, previous, universe.as_ref(), &filter, sort).await?;
        if page.unavailable != 0 {
            return Err(Error::Compatibility);
        }
        if universe
            .as_ref()
            .is_some_and(|universe| page.retained_with(universe) > 134_217_728)
        {
            return Err(Error::ScopeLimit);
        }
        let projection = display::prepare(Arc::clone(&page), kind).await?;
        (Some(page), Some(projection))
    } else {
        (None, None)
    };
    Ok(Arc::new(Snapshot {
        removed: removed.to_vec(),
        tree,
        path,
        category: None,
        page,
        display,
        universe,
        matches: None,
    }))
}

async fn load_category(
    owner: &Request,
    cursor: &Cursor,
    source: &Source,
    previous: Option<&(Request, Arc<Snapshot>)>,
    universe: Option<Arc<Page>>,
    removed: &[String],
) -> Result<Arc<Snapshot>, Error> {
    let list = if let Some((list, _)) = previous
        .filter(|(old, _)| old.authorized(owner) && old.revision.refresh == owner.revision.refresh)
        .and_then(|(_, snapshot)| snapshot.category.as_ref())
        .filter(|(list, _)| list.path == cursor.path)
    {
        Arc::clone(list)
    } else {
        categories::load(source, cursor).await?
    };
    let mut normalized = cursor.clone();
    normalized.path.clone_from(&list.path);
    if normalized.path != cursor.path
        || normalized
            .value
            .as_ref()
            .is_some_and(|value| !list.items.iter().any(|item| &item.value == value))
    {
        normalized.value = None;
    }
    let (page, display) = if let Some(value) = &normalized.value {
        let item = list
            .items
            .iter()
            .find(|item| &item.value == value)
            .ok_or(Error::Compatibility)?;
        let filter = value.rating.map_or_else(
            || Filter::Category {
                kind: cursor.kind,
                url: value.url.clone(),
            },
            Filter::Rating,
        );
        let filter = if universe.is_some() && cursor.kind == categories::Kind::Rating {
            Filter::Rating(item.score.ok_or(Error::Compatibility)?)
        } else {
            filter
        };
        let page = if universe.is_none()
            && cursor.kind == categories::Kind::Rating
            && value.rating.is_none()
        {
            catalogue::load_all(source, owner.source.id, Sort::Title, &filter).await?
        } else {
            membership(
                owner,
                source,
                previous,
                universe.as_ref(),
                &filter,
                Sort::Title,
            )
            .await?
        };
        if page.unavailable != 0
            || (matches!(
                cursor.kind,
                categories::Kind::Formats | categories::Kind::Rating
            ) && page.total != item.count)
        {
            return Err(Error::Compatibility);
        }
        if universe
            .as_ref()
            .is_some_and(|universe| page.retained_with(universe) > 134_217_728)
        {
            return Err(Error::ScopeLimit);
        }
        let projection =
            display::prepare(Arc::clone(&page), display::Kind::category(cursor.kind)).await?;
        (Some(page), Some(projection))
    } else {
        (None, None)
    };
    Ok(Arc::new(Snapshot {
        removed: removed.to_vec(),
        tree: None,
        path: None,
        category: Some((list, normalized)),
        page,
        display,
        universe,
        matches: None,
    }))
}

async fn membership(
    owner: &Request,
    source: &Source,
    previous: Option<&(Request, Arc<Snapshot>)>,
    universe: Option<&Arc<Page>>,
    filter: &Filter,
    sort: Sort,
) -> Result<Arc<Page>, Error> {
    if let Some(page) = previous
        .filter(|(old, snapshot)| {
            old.authorized(owner)
                && old.revision.refresh == owner.revision.refresh
                && same_view(old, owner, snapshot)
        })
        .and_then(|(_, snapshot)| snapshot.page.as_ref())
    {
        return Ok(Arc::clone(page));
    }
    if let Some(page) = universe.filter(|page| {
        page.records
            .iter()
            .all(|record| record.search.memberships_complete)
    }) {
        return search::membership(Arc::clone(page), filter.clone(), source.clone()).await;
    }
    catalogue::load_all(source, owner.source.id, sort, filter).await
}
