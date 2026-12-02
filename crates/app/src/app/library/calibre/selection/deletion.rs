//! Event-driven projection of a confirmed single-book removal over retained browse metadata.

use super::{display, same_view, Accepted, Reply, Request, Snapshot};
use crate::library::backend::calibre::{
    categories, error::Error, metadata::Record, source::Source,
};
use crate::library::calibre_catalogue;
use dioxus::prelude::*;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

pub(super) fn install(
    query: Memo<Request>,
    raw_response: Resource<Reply>,
    mut accepted: Signal<Accepted>,
) -> Resource<Option<Reply>> {
    // Removal changes project the retained response instead of cancelling/refetching its
    // network acquisition. A request already in flight is filtered on arrival as well.
    let response = use_resource(move || {
        let input = raw_response.read().clone();
        let current = query();
        let removed = calibre_catalogue::deletion::relevant(&current.source, current.revision);
        let fallback = accepted
            .peek()
            .as_ref()
            .filter(|(old, snapshot)| {
                old.authorized(&current) && same_view(old, &current, snapshot)
            })
            .cloned();
        async move {
            let (owner, result) = input?;
            if owner != current {
                return None;
            }
            let result = match result {
                Ok(base) => {
                    let base = fallback
                        .as_ref()
                        .filter(|(old, _)| old == &owner)
                        .map_or(base, |(_, base)| Arc::clone(base));
                    project(&owner, base, &removed).await
                }
                Err(error) => match fallback {
                    Some((_, base)) => project(&owner, base, &removed).await,
                    None => Err(error),
                },
            };
            Some((owner, result))
        }
    });
    use_effect(move || {
        let current = query();
        if accepted
            .peek()
            .as_ref()
            .is_some_and(|(old, _)| !old.authorized(&current))
        {
            accepted.set(None);
        }
        let read = response.read();
        if let Some((owner, Ok(snapshot))) = read
            .as_ref()
            .and_then(Option::as_ref)
            .filter(|(owner, _)| *owner == current && !current.revision.changing)
        {
            if accepted
                .peek()
                .as_ref()
                .is_none_or(|(old, previous)| old != owner || !Arc::ptr_eq(previous, snapshot))
            {
                accepted.set(Some((owner.clone(), Arc::clone(snapshot))));
                if raw_response
                    .read()
                    .as_ref()
                    .is_some_and(|(raw_owner, result)| raw_owner == owner && result.is_ok())
                {
                    calibre_catalogue::deletion::acknowledge(&owner.source, owner.revision);
                }
            }
        }
    });
    response
}

pub(super) async fn project(
    owner: &Request,
    base: Arc<Snapshot>,
    removed: &[String],
) -> Result<Arc<Snapshot>, Error> {
    let removed: BTreeSet<_> = removed
        .iter()
        .filter(|logical| !base.removed.contains(logical))
        .cloned()
        .collect();
    if removed.is_empty() {
        return Ok(base);
    }
    let mut records = BTreeMap::<String, Arc<Record>>::new();
    for page in [base.page.as_ref(), base.universe.as_ref()]
        .into_iter()
        .flatten()
    {
        for record in &page.records {
            if removed.contains(record.identity.locator()) {
                records
                    .entry(record.identity.locator().to_owned())
                    .or_insert_with(|| Arc::clone(record));
            }
        }
    }
    let deleted: Vec<_> = records.into_values().collect();
    let incomplete = deleted.len() != removed.len();
    let filter = |page: &Arc<crate::library::backend::calibre::catalogue::Page>| {
        let mut rows = Vec::with_capacity(page.records.len());
        for record in &page.records {
            if !removed.contains(record.identity.locator()) {
                rows.push(Arc::clone(record));
            }
        }
        if rows.len() == page.records.len() {
            Arc::clone(page)
        } else {
            page.selection(rows)
        }
    };
    let page = base.page.as_ref().map(filter);
    let universe = base.universe.as_ref().map(filter);
    let tree = if let Some(tree) = &base.tree {
        match if incomplete {
            Err(Error::Compatibility)
        } else {
            tree.without(&deleted)
        } {
            Ok(tree) => Some(Arc::new(tree)),
            Err(_) => Some(
                crate::library::backend::calibre::tags::load(&Source::parse(&owner.source.uri)?)
                    .await?,
            ),
        }
    } else {
        None
    };
    let mut path = base.path.clone();
    if let (Some(tree), Some(current)) = (&tree, path.as_mut()) {
        while tree.node(current).is_none() {
            *current = current.parent().unwrap_or_default();
        }
    }
    let category = project_category(owner, &base, &deleted, incomplete).await?;
    let kind = category
        .as_ref()
        .map_or(display::Kind::Folder, |(_, cursor)| {
            if cursor.value.is_some() {
                display::Kind::category(cursor.kind)
            } else {
                display::Kind::Server
            }
        });
    let projection = match &page {
        Some(page) => Some(display::prepare(Arc::clone(page), kind).await?),
        None => None,
    };
    let mut applied = base.removed.clone();
    applied.extend(removed);
    Ok(Arc::new(Snapshot {
        tree,
        path,
        category,
        page,
        display: projection,
        universe,
        matches: None,
        removed: applied,
    }))
}

async fn project_category(
    owner: &Request,
    base: &Snapshot,
    deleted: &[Arc<Record>],
    incomplete: bool,
) -> Result<Option<(Arc<categories::List>, categories::Cursor)>, Error> {
    Ok(if let Some((list, cursor)) = &base.category {
        let source = Source::parse(&owner.source.uri)?;
        let list =
            match if incomplete || !list.children.is_empty() || cursor.path != cursor.kind.key() {
                Err(Error::Compatibility)
            } else {
                list.without(cursor.kind, deleted)
            } {
                Ok(list) => Arc::new(list),
                // Only this affected category's values are revalidated; never load All book metadata.
                Err(_) => categories::load(&source, cursor).await?,
            };
        let mut cursor = cursor.clone();
        cursor.path.clone_from(&list.path);
        if cursor
            .value
            .as_ref()
            .is_some_and(|value| !list.items.iter().any(|item| item.value == *value))
        {
            cursor.value = None;
        }
        Some((list, cursor))
    } else {
        None
    })
}
