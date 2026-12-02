//! Server-owned category values and their exact memberships.

pub mod rating;
pub mod routes;
pub mod special;

use super::{client::session::Session, error::Error, source::Source};
use crate::{i18n::tr, library::creds::calibre};
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, sync::Arc};

const PAGE_SIZE: u64 = 128;

/// Delivered API categories; physical-library sorting is independent.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    /// Server series identities, not author/title grouping.
    Series,
    /// Exact server author identities.
    Authors,
    /// Exact server publisher identities.
    Publisher,
    /// All server representations, including unsupported reader formats.
    Formats,
    /// Exact rating identities, independent of rounded star labels.
    Rating,
}

impl Kind {
    ebook_engine::traceable_const! {
    /// Machine key used in category routes.
    #[must_use]
    #[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument)]
    pub fn key(self) -> &'static str {
        match self {
            Self::Series => "series",
            Self::Authors => "authors",
            Self::Publisher => "publisher",
            Self::Formats => "formats",
            Self::Rating => "rating",
        }
    }
    }

    /// Localized selector caption, never a membership key.
    #[must_use]
    #[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument)]
    pub fn label(self) -> String {
        tr(match self {
            Self::Series => "calibre.category.series",
            Self::Authors => "calibre.category.authors",
            Self::Publisher => "calibre.category.publisher",
            Self::Formats => "calibre.category.formats",
            Self::Rating => "calibre.category.rating",
        })
    }
}

/// Source-qualified persistence keeps this route with its original displayed value.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Value {
    /// Exact API label, or a verified numeric rating caption; refresh validates both.
    pub name: String,
    /// Validated category membership link; formats select via an exact typed predicate.
    pub url: String,
    /// Exact metadata refinement for a half-star value hidden by a merged API category.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rating: Option<rating::Rating>,
}

/// Category node and optional exact membership selected beneath it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cursor {
    /// Requested API category.
    pub kind: Kind,
    /// Machine key, including server-supplied hierarchical subcategory segments.
    pub path: String,
    /// None displays values; Some displays that value's complete book shelf.
    pub value: Option<Value>,
}

impl Cursor {
    /// Enter a machine category root.
    #[must_use]
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn root(kind: Kind) -> Self {
        Self {
            kind,
            path: kind.key().to_owned(),
            value: None,
        }
    }

    /// Return to values or to the parent API subcategory; root has no parent.
    #[must_use]
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn parent(&self) -> Option<Self> {
        if self.value.is_some() {
            return Some(Self {
                value: None,
                ..self.clone()
            });
        }
        self.path.rsplit_once('.').map(|(parent, _)| Self {
            kind: self.kind,
            path: parent.to_owned(),
            value: None,
        })
    }

    /// Validate persisted input without trusting a displayed name as a route.
    ///
    /// # Errors
    /// Rejects excessive, foreign or malformed category/membership routes.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn validate(&self, source: &Source) -> Result<(), Error> {
        routes::category(source, self.kind, &self.path)?;
        if let Some(value) = &self.value {
            if !valid_name(&value.name) {
                return Err(Error::Compatibility);
            }
            routes::membership(source, self.kind, &value.url)?;
            if value
                .rating
                .is_some_and(|score| self.kind != Kind::Rating || !score.rated())
            {
                return Err(Error::Compatibility);
            }
        }
        Ok(())
    }
}

/// API-issued child node, not an inferred dotted physical folder.
pub struct Child {
    /// Visible server label.
    pub name: String,
    /// Validated machine subcategory key.
    pub path: String,
}

/// One exact value and the API's direct membership count.
pub struct Item {
    /// Name and membership route from the same response.
    pub value: Value,
    /// Book count returned by the authorized server.
    pub count: u64,
    /// Verified exact rating score; never parsed back from a visible caption.
    pub score: Option<rating::Rating>,
}

/// Complete bounded values at one API category node.
pub struct List {
    /// Current API machine key after deleted-node recovery.
    pub path: String,
    /// Immediate server-supplied subcategories in server order.
    pub children: Vec<Child>,
    /// Complete server value order, with transport pages consumed internally.
    pub items: Vec<Item>,
}

impl List {
    /// Remove exact retained memberships without refetching unaffected category values.
    ///
    /// # Errors
    /// Rejects missing membership provenance or contradictory counts.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn without(
        &self,
        kind: Kind,
        records: &[Arc<super::metadata::Record>],
    ) -> Result<Self, Error> {
        let mut items = Vec::with_capacity(self.items.len());
        for item in &self.items {
            let mut removed = 0;
            for record in records {
                let matches = match kind {
                    Kind::Formats => record
                        .formats
                        .iter()
                        .any(|format| format.name.eq_ignore_ascii_case(&item.value.name)),
                    Kind::Rating => record.rating == item.score && record.rating.is_some(),
                    _ => {
                        if !record.search.memberships_complete {
                            return Err(Error::Compatibility);
                        }
                        record
                            .search
                            .members
                            .iter()
                            .any(|member| member.url == item.value.url)
                    }
                };
                if matches {
                    removed += 1;
                }
            }
            let count = item
                .count
                .checked_sub(removed)
                .ok_or(Error::Compatibility)?;
            if count > 0 {
                items.push(Item {
                    value: item.value.clone(),
                    count,
                    score: item.score,
                });
            }
        }
        Ok(Self {
            path: self.path.clone(),
            children: self
                .children
                .iter()
                .map(|child| Child {
                    name: child.name.clone(),
                    path: child.path.clone(),
                })
                .collect(),
            items,
        })
    }
}

#[derive(Deserialize)]
struct RawChild {
    name: String,
    url: String,
}
#[derive(Deserialize)]
struct RawItem {
    name: String,
    count: u64,
    url: String,
}
#[derive(Deserialize)]
struct RawPage {
    base_url: String,
    total_num: u64,
    offset: u64,
    num: u64,
    sort: String,
    sort_order: String,
    items: Vec<RawItem>,
    subcategories: Vec<RawChild>,
}

fn valid_name(name: &str) -> bool {
    !name.trim().is_empty() && name.len() <= 8192 && !name.chars().any(char::is_control)
}

/// Read every bounded page of one machine category with current protected credentials.
/// Missing roots remain errors; a deleted selected subcategory recovers to its root.
///
/// # Errors
/// Reports authentication, access, missing roots, invalid routes and incomplete responses.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub async fn load(source: &Source, cursor: &Cursor) -> Result<Arc<List>, Error> {
    cursor.validate(source)?;
    let uri = source.locator();
    let credentials = tokio::task::spawn_blocking(move || calibre::load(&uri))
        .await
        .map_err(|_| Error::Storage)??;
    let mut session = Session::new(source.base(), credentials.map(Arc::new))?;
    if let Some((parent, _)) = cursor.path.rsplit_once('.') {
        let list = match enumerate(&mut session, source, cursor.kind, parent).await {
            Err(Error::Missing) => {
                enumerate(&mut session, source, cursor.kind, cursor.kind.key()).await?
            }
            result => result?,
        };
        if !list.children.iter().any(|child| child.path == cursor.path) {
            let root = if list.path == cursor.kind.key() {
                list
            } else {
                enumerate(&mut session, source, cursor.kind, cursor.kind.key()).await?
            };
            return Ok(Arc::new(root));
        }
    }
    let result = enumerate(&mut session, source, cursor.kind, &cursor.path).await;
    let list = match result {
        Err(Error::Missing) if cursor.path != cursor.kind.key() => {
            enumerate(&mut session, source, cursor.kind, cursor.kind.key()).await?
        }
        result => result?,
    };
    Ok(Arc::new(list))
}

async fn enumerate(
    session: &mut Session,
    source: &Source,
    kind: Kind,
    path: &str,
) -> Result<List, Error> {
    let base = routes::category(source, kind, path)?;
    let mut items = Vec::with_capacity(128);
    let mut children = Vec::new();
    let mut routes_seen = HashSet::new();
    let mut offset = 0_u64;
    let mut total = None;
    let mut bytes = 0_usize;
    let mut child_identity = None;
    loop {
        let mut url = base.clone();
        url.query_pairs_mut()
            .append_pair("num", &PAGE_SIZE.to_string())
            .append_pair("offset", &offset.to_string())
            .append_pair("sort", "name")
            .append_pair("sort_order", "asc");
        let page: RawPage = session.json(url, 8_388_608).await?;
        let end = offset.checked_add(page.num).ok_or(Error::Compatibility)?;
        if page.offset != offset
            || page.num != page.items.len() as u64
            || page.num > PAGE_SIZE
            || page.total_num > 10_000
            || end > page.total_num
            || (page.num == 0 && end < page.total_num)
            || page.sort != "name"
            || page.sort_order != "asc"
            || total.is_some_and(|old| old != page.total_num)
            || session.resolve(&page.base_url)? != base
            || page.subcategories.len() > 10_000
            || (kind == Kind::Rating && (page.total_num > 10 || !page.subcategories.is_empty()))
        {
            return Err(Error::Compatibility);
        }
        total = Some(page.total_num);
        let mut identities = Vec::with_capacity(page.subcategories.len());
        let mut child_routes = HashSet::with_capacity(page.subcategories.len());
        for child in page.subcategories {
            if !valid_name(&child.name) {
                return Err(Error::Compatibility);
            }
            let next = routes::decode_category(source, kind, &child.url)?;
            let suffix = next
                .strip_prefix(&format!("{path}."))
                .ok_or(Error::Compatibility)?;
            if suffix.is_empty() || suffix.contains('.') || !child_routes.insert(next.clone()) {
                return Err(Error::Compatibility);
            }
            identities.push((child.name, next));
        }
        if child_identity
            .as_ref()
            .is_some_and(|previous| previous != &identities)
        {
            return Err(Error::Compatibility);
        }
        if child_identity.is_none() {
            children.reserve(identities.len());
            for (name, path) in &identities {
                bytes = bytes.saturating_add(name.len() + path.len());
                children.push(Child {
                    name: name.clone(),
                    path: path.clone(),
                });
            }
            child_identity = Some(identities);
        }
        for item in page.items {
            let url = routes::membership(source, kind, &item.url)?.to_string();
            if item.name.len() > 8192 || item.count > 100_000 || !routes_seen.insert(url.clone()) {
                return Err(Error::Compatibility);
            }
            for item in special::items(session, source, kind, item.name, &url, item.count).await? {
                if !valid_name(&item.value.name) || items.len() >= 10_000 {
                    return Err(Error::Compatibility);
                }
                bytes = bytes.saturating_add(item.value.name.len() + item.value.url.len());
                items.push(item);
            }
        }
        if bytes > 8_388_608 {
            return Err(Error::Compatibility);
        }
        offset = end;
        if offset == page.total_num {
            return Ok(List {
                path: path.to_owned(),
                children,
                items,
            });
        }
    }
}
