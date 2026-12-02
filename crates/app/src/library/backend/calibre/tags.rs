//! Paginated tag-only enumeration. Follow category links, not book metadata membership scans.

pub mod tree;
use super::{client::session::Session, error::Error, source::Source};
use crate::library::creds::calibre;
use serde::Deserialize;
use std::{
    collections::{HashSet, VecDeque},
    sync::Arc,
};
use tokio::sync::Semaphore;
use tree::Tree;

static TREES: Semaphore = Semaphore::const_new(2);
const TAG_PAGE: u64 = 128;

#[derive(Deserialize)]
struct Category {
    url: String,
}
#[derive(Deserialize)]
struct Item {
    name: String,
    count: u64,
    url: String,
}
#[derive(Deserialize)]
struct TagPage {
    base_url: String,
    total_num: u64,
    offset: u64,
    num: u64,
    sort: String,
    sort_order: String,
    items: Vec<Item>,
    subcategories: Vec<Category>,
}

/// Read a bounded complete tag index, including server-side hierarchy category links.
/// Source/account ownership and cancellation belong to the mounted folder resource.
///
/// # Errors
/// Reports authentication/transport, unsafe routes, incomplete pages and resource limits.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub async fn load(source: &Source) -> Result<Arc<Tree>, Error> {
    let uri = source.locator();
    let credentials = tokio::task::spawn_blocking(move || calibre::load(&uri))
        .await
        .map_err(|_| Error::Storage)??;
    // Configuration is accepted only after the connection form's explicit HTTP consent.
    let mut session = Session::new(source.base(), credentials.map(Arc::new))?;
    let categories: Vec<Category> = session
        .json(
            session.endpoint(&["ajax", "categories", source.library()])?,
            131_072,
        )
        .await?;
    if categories.len() > 512 {
        return Err(Error::Compatibility);
    }
    let expected = session.endpoint(&["ajax", "category", "74616773", source.library()])?;
    let mut queue = VecDeque::with_capacity(16);
    // Discovered paths cover both queued and completed categories without scanning the queue.
    let mut seen = HashSet::with_capacity(16);
    for category in categories {
        let url = session.resolve(&category.url)?;
        if url.path() == expected.path() && seen.insert(url.path().to_owned()) {
            queue.push_back(url);
        }
    }
    let mut items = Vec::with_capacity(128);
    let mut name_bytes = 0_usize;
    while let Some(base) = queue.pop_front() {
        if seen.len() > 10_000 {
            return Err(Error::Compatibility);
        }
        let prefix = category_prefix(&session, source, base.as_str())?;
        let mut offset = 0_u64;
        let mut total = None;
        loop {
            let mut url = base.clone();
            url.set_query(None);
            url.query_pairs_mut()
                .append_pair("num", &TAG_PAGE.to_string())
                .append_pair("offset", &offset.to_string())
                .append_pair("sort", "name")
                .append_pair("sort_order", "asc");
            // Calibre repeats its complete subcategory header alongside the bounded item page.
            let page: TagPage = session.json(url, 8_388_608).await?;
            let end = offset.checked_add(page.num).ok_or(Error::Compatibility)?;
            if page.offset != offset
                || page.num != page.items.len() as u64
                || page.num > TAG_PAGE
                || page.total_num > 10_000
                || end > page.total_num
                || (page.num == 0 && end < page.total_num)
                || page.sort != "name"
                || page.sort_order != "asc"
                || total.is_some_and(|n| n != page.total_num)
                || session.resolve(&page.base_url)?.path() != base.path()
                || page.subcategories.len() > 10_000
            {
                return Err(Error::Compatibility);
            }
            total = Some(page.total_num);
            for category in page.subcategories {
                category_prefix(&session, source, &category.url)?;
                let next = session.resolve(&category.url)?;
                if seen.insert(next.path().to_owned()) {
                    queue.push_back(next);
                }
                if seen.len() > 10_000 {
                    return Err(Error::Compatibility);
                }
            }
            for item in page.items {
                validate_membership(&session, source, &item.url)?;
                let name = match &prefix {
                    None => item.name,
                    Some(prefix) => format!("{prefix}.{}", item.name),
                };
                name_bytes = name_bytes.saturating_add(name.len());
                if items.len() >= 10_000 || name_bytes > 8_388_608 {
                    return Err(Error::Compatibility);
                }
                items.push((name, item.count, item.url));
            }
            offset = end;
            if offset == page.total_num {
                break;
            }
        }
    }
    let permit = TREES.acquire().await.map_err(|_| Error::Compatibility)?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        Tree::build(items).map(Arc::new)
    })
    .await
    .map_err(|_| Error::Compatibility)?
}

fn category_prefix(
    session: &Session,
    source: &Source,
    value: &str,
) -> Result<Option<String>, Error> {
    let url = session.resolve(value)?;
    let stem = session.endpoint(&["ajax", "category"])?;
    let route = url
        .path()
        .strip_prefix(&format!("{}/", stem.path()))
        .ok_or(Error::Compatibility)?;
    let (encoded, library) = route.split_once('/').ok_or(Error::Compatibility)?;
    if session
        .endpoint(&["ajax", "category", encoded, source.library()])?
        .path()
        != url.path()
        || library.is_empty()
        || encoded.len() % 2 != 0
        || encoded.len() > 16_384
        || !encoded.bytes().all(|ch| ch.is_ascii_hexdigit())
    {
        return Err(Error::Compatibility);
    }
    let bytes = (0..encoded.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&encoded[i..i + 2], 16).map_err(|_| Error::Compatibility))
        .collect::<Result<Vec<_>, _>>()?;
    let name = String::from_utf8(bytes).map_err(|_| Error::Compatibility)?;
    if name == "tags" {
        Ok(None)
    } else {
        name.strip_prefix("tags.")
            // Empty here is meaningful: the server's tags. category contains leading-dot tags.
            .map(|name| Some(name.to_owned()))
            .ok_or(Error::Compatibility)
    }
}

pub(super) fn validate_membership(
    session: &Session,
    source: &Source,
    value: &str,
) -> Result<(), Error> {
    let url = session.resolve(value)?;
    let stem = session.endpoint(&["ajax", "books_in", "74616773"])?;
    let rest = url
        .path()
        .strip_prefix(&format!("{}/", stem.path()))
        .ok_or(Error::Compatibility)?;
    let (item, _) = rest.split_once('/').ok_or(Error::Compatibility)?;
    if item.is_empty()
        || !item.bytes().all(|ch| ch.is_ascii_hexdigit())
        || session
            .endpoint(&["ajax", "books_in", "74616773", item, source.library()])?
            .path()
            != url.path()
    {
        return Err(Error::Compatibility);
    }
    Ok(())
}
