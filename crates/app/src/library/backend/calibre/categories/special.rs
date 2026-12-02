//! Verified format predicates and rating captions, never inferred from display stars.

use super::{rating::Rating, routes, Item, Kind, Value};
use crate::library::backend::calibre::{
    catalogue::{self, Filter, Sort},
    client::session::Session,
    error::Error,
    source::Source,
};
use serde::Deserialize;

/// Exact format predicate validated against the configured source's category route.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Format {
    name: String,
    normalized: String,
}

impl Format {
    /// Decode a server representation, not a numeric category identity.
    ///
    /// # Errors
    /// Rejects foreign routes and format names outside the existing bounded grammar.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn from_route(source: &Source, url: &str) -> Result<Self, Error> {
        let (_, name) = routes::membership_value(source, Kind::Formats, url)?;
        Ok(Self {
            normalized: name.to_lowercase(),
            name,
        })
    }

    /// Safe exact Calibre grammar; names remain quoted literals, including punctuation.
    #[must_use]
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn query(&self) -> String {
        let name = self.name.replace('\\', "\\\\").replace('"', "\\\"");
        format!("formats:\"={name}\"")
    }

    /// Confirm metadata still has the requested representation without changing its identity.
    #[must_use]
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn matches(&self, name: &str) -> bool {
        self.normalized == name
    }
}

#[derive(Deserialize)]
struct Fields {
    rating: Vec<Option<u8>>,
}

#[derive(Deserialize)]
struct Sample {
    book_ids: Vec<u64>,
    total_num: u64,
    offset: u64,
    num: u64,
    sort: String,
    sort_order: String,
    base_url: String,
    additional_fields: Fields,
}

/// Preserve exact rating routes; recover scores hidden by Calibre's rounded-name merging.
pub(super) async fn items(
    session: &mut Session,
    source: &Source,
    kind: Kind,
    name: String,
    url: &str,
    count: u64,
) -> Result<Vec<Item>, Error> {
    if kind == Kind::Formats {
        let (_, format) = routes::membership_value(source, kind, url)?;
        if name != format {
            return Err(Error::Compatibility);
        }
    }
    if kind != Kind::Rating {
        return Ok(vec![Item {
            value: Value {
                name,
                url: url.to_owned(),
                rating: None,
            },
            count,
            score: None,
        }]);
    }
    let base = routes::membership(source, kind, url)?;
    let mut request = base.clone();
    request
        .query_pairs_mut()
        .append_pair("num", "1")
        .append_pair("offset", "0")
        .append_pair("sort", "title")
        .append_pair("sort_order", "asc")
        .append_pair("get_additional_fields", "rating");
    let sample: Sample = session.json(request, 8192).await?;
    if sample.total_num > count
        || sample.total_num == 0
        || sample.offset != 0
        || sample.num != 1
        || sample.book_ids.len() != 1
        || sample.book_ids.contains(&0)
        || sample.sort != "title"
        || sample.sort_order != "asc"
        || sample.additional_fields.rating.len() != 1
        || routes::membership(source, kind, &sample.base_url)? != base
    {
        return Err(Error::Compatibility);
    }
    // Calibre books_in returns the stored 0..10 half-star units; ajax/book divides by two.
    let score = Rating::try_from(sample.additional_fields.rating[0].ok_or(Error::Compatibility)?)?;
    if !score.rated() {
        return Err(Error::Compatibility);
    }
    let mut values = vec![Item {
        value: Value {
            name: score.label(),
            url: url.to_owned(),
            rating: None,
        },
        count: sample.total_num,
        score: Some(score),
    }];
    if sample.total_num != count {
        // Only merged groups demand metadata; ordinary exact routes remain preferred.
        let group =
            catalogue::load_all(source, 0, Sort::Title, &Filter::RatingGroup(score)).await?;
        if group.total != count || group.unavailable != 0 {
            return Err(Error::Compatibility);
        }
        let mut primary = 0_u64;
        let mut secondary = None;
        let mut secondary_count = 0_u64;
        for record in &group.records {
            let actual = record.rating.ok_or(Error::Compatibility)?;
            if !actual.rated() || !actual.same_bucket(score) {
                return Err(Error::Compatibility);
            }
            if actual == score {
                primary += 1;
            } else {
                if secondary.is_some_and(|old| old != actual) {
                    return Err(Error::Compatibility);
                }
                secondary = Some(actual);
                secondary_count += 1;
            }
        }
        if primary != sample.total_num || secondary_count == 0 {
            return Err(Error::Compatibility);
        }
        let secondary = secondary.ok_or(Error::Compatibility)?;
        values.push(Item {
            value: Value {
                name: secondary.label(),
                url: url.to_owned(),
                rating: Some(secondary),
            },
            count: secondary_count,
            score: Some(secondary),
        });
    }
    Ok(values)
}
