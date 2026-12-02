//! Complete selected metadata shelves; bounded server pages remain an internal transport detail.

mod batch;
mod languages;
pub mod search;

use super::{
    categories::{rating::Rating, special::Format, Kind},
    client::session::Session,
    error::Error,
    metadata::{RawRecord, Record},
    source::Source,
};
use crate::library::creds::calibre;
use serde::Deserialize;
use std::{
    collections::HashSet,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
};

/// Maximum metadata batch; complete views never fetch book-format files.
pub const PAGE_SIZE: u64 = 24;
static REQUESTS: AtomicU64 = AtomicU64::new(1);

/// Exact server-side membership, independent of displayed breadcrumbs and card identity.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Filter {
    /// The server's authorized catalogue, still paginated.
    #[default]
    All,
    /// Books without tags, selected independently of loaded All pages.
    Untagged,
    /// Exact category membership, not Calibre's case-folding text search.
    Tag {
        /// Original name verifies returned metadata without changing book identity.
        name: String,
        /// Validated server-returned `books_in` link for this exact tag.
        url: String,
    },
    /// Exact category identity, already revalidated in its parent values.
    Category {
        /// Machine category, never physical library sorting.
        kind: super::categories::Kind,
        /// Validated source/category/value membership route.
        url: String,
    },
    /// Complete server bucket demanded only to recover a merged rating category.
    RatingGroup(Rating),
    /// Exact half-star score: server bucket plus mandatory numeric metadata refinement.
    Rating(Rating),
}

impl Filter {
    fn includes(&self, tags: &[String]) -> bool {
        match self {
            Self::All | Self::Category { .. } | Self::Rating(_) | Self::RatingGroup(_) => true,
            Self::Untagged => tags.is_empty(),
            Self::Tag { name, .. } => tags.contains(name),
        }
    }

    /// Search predicates only where exact membership links cannot be consumed.
    ///
    /// # Errors
    /// Rejects foreign or malformed format category routes.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn query(&self, source: &Source) -> Result<Option<String>, Error> {
        match self {
            Self::All => Ok(Some(String::new())),
            Self::Untagged => Ok(Some("tags:false".to_owned())),
            Self::Rating(score) | Self::RatingGroup(score) => Ok(Some(score.bucket_query())),
            Self::Category {
                kind: Kind::Formats,
                url,
            } => Ok(Some(Format::from_route(source, url)?.query())),
            Self::Tag { .. } | Self::Category { .. } => Ok(None),
        }
    }

    fn route(
        &self,
        session: &Session,
        source: &Source,
        sort: Sort,
    ) -> Result<(reqwest::Url, &'static str), Error> {
        match self {
            Self::Tag { url, .. } => {
                super::tags::validate_membership(session, source, url)?;
                Ok((session.resolve(url)?, "title"))
            }
            Self::Category { kind, url } if *kind != Kind::Formats => Ok((
                super::categories::routes::membership(source, *kind, url)?,
                "title",
            )),
            _ => Ok((
                session.endpoint(&["ajax", "search", source.library()])?,
                sort.query(),
            )),
        }
    }
}

/// Verified Calibre server ordering, separate from local/SMB client sorting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sort {
    Title,
}

impl Sort {
    /// Secondary ID makes page boundaries deterministic when titles/authors tie.
    #[must_use]
    pub const fn query(self) -> &'static str {
        match self {
            Self::Title => "title,id",
        }
    }
}

/// Authorized metadata selection; public consumers receive only a fully consumed shelf.
pub struct Page {
    /// Unique in-process request identity; UUID-less card keys remain nonpersistent.
    pub request: u64,
    /// Bounded card records in the server's original order.
    pub records: Vec<Arc<Record>>,
    /// Number of IDs consumed, including unavailable or duplicate metadata.
    pub consumed: u64,
    /// Complete selection total; exact score refinements count only matching metadata.
    pub total: u64,
    /// Null or duplicate logical metadata is explicit, not an empty successful library.
    pub unavailable: usize,
    /// Returned page base plus bounded continuation parameters.
    pub next: Option<String>,
    /// Shared pool/account for visible covers; never serializable or a disk cache.
    pub session: Session,
    retained: usize,
    origin: u64,
    labels: Option<Arc<languages::Labels>>,
}

impl PartialEq for Page {
    fn eq(&self, other: &Self) -> bool {
        self.request == other.request
    }
}

impl Page {
    ebook_engine::traceable_const! {
    /// Stable metadata acquisition generation, unchanged by local query refinements.
    #[must_use]
    #[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument(skip_all))]
    pub fn origin(&self) -> u64 { self.origin }
    }
    /// Publish shared metadata for a locally refined selection without another API request.
    #[must_use]
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn selection(&self, records: Vec<Arc<Record>>) -> Arc<Self> {
        let retained = records
            .iter()
            .map(|record| record.retained_text_bytes())
            .sum::<usize>()
            + languages::retained(self.labels.as_deref());
        Arc::new(Self {
            request: REQUESTS.fetch_add(1, Ordering::Relaxed),
            total: records.len() as u64,
            consumed: records.len() as u64,
            records,
            unavailable: 0,
            next: None,
            session: self.session.fork(),
            retained,
            origin: self.origin,
            labels: self.labels.clone(),
        })
    }

    /// Shared candidate-derived views count their retained text only once.
    #[must_use]
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn retained_with(&self, other: &Self) -> usize {
        if self.origin == other.origin {
            self.retained.max(other.retained)
        } else {
            self.retained.saturating_add(other.retained)
        }
    }
}

#[derive(Deserialize)]
struct PageIds {
    book_ids: Vec<u64>,
    total_num: u64,
    offset: u64,
    num: u64,
    sort: String,
    sort_order: String,
    base_url: String,
    bad_restriction: Option<String>,
    query: Option<String>,
}

/// Read every bounded metadata page of the selected view before publishing one continuous shelf.
/// Protocol cursors never become user-facing pagination. Book files are never acquired.
///
/// # Errors
/// Reports incomplete/changed selections, transport failures and retained metadata limits.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub async fn load_all(
    source: &Source,
    library_id: u32,
    sort: Sort,
    filter: &Filter,
) -> Result<Arc<Page>, Error> {
    #[cfg(feature = "perf_metrics")]
    let started = std::time::Instant::now();
    let uri = source.locator();
    let credentials = tokio::task::spawn_blocking(move || calibre::load(&uri))
        .await
        .map_err(|_| Error::Storage)??;
    // The source was configured only after explicit cleartext HTTP consent.
    let mut session = Session::new(source.base(), credentials.map(Arc::new))?;
    let request = REQUESTS.fetch_add(1, Ordering::Relaxed);
    let mut records = Vec::with_capacity(24);
    let mut identities = HashSet::with_capacity(24);
    let mut routing = HashSet::with_capacity(24);
    let mut total = None;
    let mut offset = 0_u64;
    let mut continuation = None::<String>;
    let mut unavailable = 0;
    let mut retained_text = 0_usize;
    let mut labels = None;
    loop {
        let page = load_page(
            source,
            library_id,
            sort,
            offset,
            continuation.as_deref(),
            filter,
            (session, labels),
        )
        .await?;
        let page = Arc::try_unwrap(page).map_err(|_| Error::Compatibility)?;
        labels = page.labels.clone();
        if page.total > 100_000 {
            return Err(Error::ScopeLimit);
        }
        if total.is_some_and(|expected| expected != page.total) {
            return Err(Error::Compatibility);
        }
        total = Some(page.total);
        unavailable += page.unavailable;
        for record in page.records {
            if !routing.insert(record.id)
                || !identities.insert(record.identity.locator().to_owned())
            {
                unavailable += 1;
                continue;
            }
            retained_text = retained_text.saturating_add(record.retained_text_bytes());
            if retained_text.saturating_add(languages::retained(labels.as_deref())) > 134_217_728 {
                return Err(Error::ScopeLimit);
            }
            records.push(record);
        }
        offset = offset
            .checked_add(page.consumed)
            .ok_or(Error::Compatibility)?;
        if page.next.is_none() {
            if offset != page.total {
                return Err(Error::Compatibility);
            }
            let selected_total = if matches!(filter, Filter::Rating(_)) {
                records.len() as u64
            } else {
                page.total
            };
            #[cfg(feature = "perf_metrics")]
            crate::perf_metrics::record(crate::perf_metrics::Event::CalibreSearch {
                phase: if matches!(filter, Filter::All) {
                    "candidates"
                } else {
                    "membership"
                },
                operation: request,
                records: records.len(),
                bytes: retained_text,
                duration_us: u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX),
                complete: unavailable == 0 && records.iter().all(|record| record.search.complete),
            });
            return Ok(Arc::new(Page {
                request,
                records,
                consumed: offset,
                total: selected_total,
                unavailable,
                next: None,
                session: page.session,
                retained: retained_text + languages::retained(labels.as_deref()),
                origin: request,
                labels,
            }));
        }
        continuation = page.next;
        session = page.session;
    }
}

/// Fetch one bounded page, following the server's returned continuation when supplied.
/// No acquisition link or book parser is used in this path.
///
/// # Errors
/// Reports credential/access failures, invalid cursor/order/metadata and transport limits.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
#[allow(
    clippy::too_many_lines,
    reason = "one bounded ID-to-metadata page transaction with a single account owner"
)]
async fn load_page(
    source: &Source,
    library_id: u32,
    sort: Sort,
    offset: u64,
    continuation: Option<&str>,
    filter: &Filter,
    transport: (Session, Option<Arc<languages::Labels>>),
) -> Result<Arc<Page>, Error> {
    let (mut session, mut labels) = transport;
    let (expected, ordering) = filter.route(&session, source, sort)?;
    let mut query = match continuation {
        Some(link) => session.resolve(link)?,
        None => expected.clone(),
    };
    if query.path() != expected.path() {
        return Err(Error::Compatibility);
    }
    query.set_query(None);
    query
        .query_pairs_mut()
        .append_pair("num", &PAGE_SIZE.to_string())
        .append_pair("offset", &offset.to_string())
        .append_pair("sort", ordering)
        .append_pair("sort_order", "asc");
    let search = filter.query(source)?;
    if let Some(search) = &search {
        query.query_pairs_mut().append_pair("query", search);
    }
    let ids: PageIds = session.json(query, 131_072).await?;
    validate(&ids, offset, ordering)?;
    if search
        .as_deref()
        .is_some_and(|query| ids.query.as_deref() != Some(query))
    {
        return Err(Error::Compatibility);
    }
    let returned = session.resolve(&ids.base_url)?;
    if returned.path() != expected.path() {
        return Err(Error::Compatibility);
    }
    let request = REQUESTS.fetch_add(1, Ordering::Relaxed);
    let exact_format = match filter {
        Filter::Category {
            kind: Kind::Formats,
            url,
        } => Some(Format::from_route(source, url)?),
        _ => None,
    };
    let mut records = Vec::with_capacity(ids.book_ids.len());
    let mut unavailable = 0;
    if !ids.book_ids.is_empty() {
        let mut metadata = batch::load(
            &mut session,
            source,
            library_id,
            request,
            &ids.book_ids,
            &mut labels,
        )
        .await?;
        let mut identities = HashSet::with_capacity(ids.book_ids.len());
        for id in &ids.book_ids {
            let Some(record) = metadata.remove(id).flatten() else {
                unavailable += 1;
                continue;
            };
            let format_matches = exact_format
                .as_ref()
                .is_none_or(|format| record.formats.iter().any(|item| format.matches(&item.name)));
            if !filter.includes(&record.tags) || !format_matches {
                unavailable += 1;
                continue;
            }
            if let Filter::Rating(score) | Filter::RatingGroup(score) = filter {
                let actual = record.rating.ok_or(Error::Compatibility)?;
                if !actual.same_bucket(*score) {
                    return Err(Error::Compatibility);
                }
                if matches!(filter, Filter::Rating(_)) && actual != *score {
                    // This is an expected neighbour in the coarse bucket, not unavailable metadata.
                    continue;
                }
            }
            if identities.insert(record.identity.locator().to_owned()) {
                records.push(record);
            } else {
                unavailable += 1;
            }
        }
    }
    let consumed = ids.num;
    let next = if offset
        .checked_add(consumed)
        .is_some_and(|end| end < ids.total_num)
    {
        Some(returned.to_string())
    } else {
        None
    };
    let retained = records
        .iter()
        .map(|record| record.retained_text_bytes())
        .sum::<usize>()
        + languages::retained(labels.as_deref());
    Ok(Arc::new(Page {
        request,
        records,
        consumed,
        total: ids.total_num,
        unavailable,
        next,
        session,
        retained,
        origin: request,
        labels,
    }))
}

fn validate(ids: &PageIds, offset: u64, ordering: &str) -> Result<(), Error> {
    if ids.bad_restriction.is_some() {
        return Err(Error::Access);
    }
    if ids.offset != offset
        || ids.num != ids.book_ids.len() as u64
        || ids.num > PAGE_SIZE
        || ids.sort != ordering
        || ids.sort_order != "asc"
        || offset > ids.total_num
        || ids.book_ids.contains(&0)
        || offset
            .checked_add(ids.num)
            .is_none_or(|end| end > ids.total_num)
        || (ids.num == 0 && offset < ids.total_num)
    {
        return Err(Error::Compatibility);
    }

    Ok(())
}
