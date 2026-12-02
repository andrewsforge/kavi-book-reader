//! Owned cancelable literal matching and direct-membership summaries, never per-value network fanout.

use super::{Error, Page, Record};
use crate::library::backend::calibre::{
    categories::{rating::Rating, Kind},
    tags::tree::Path,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};
use tokio::sync::Semaphore;

static WORK: Semaphore = Semaphore::const_new(2);

/// Candidate scope is independent of text; exact values already have a complete membership page.
#[derive(Clone)]
pub enum Scope {
    /// Entire supplied membership page.
    Exact,
    /// Exact typed ancestor, including direct and descendant tag memberships.
    Tag(Path),
    /// API category branch; its names are original metadata, never translated display labels.
    Category { kind: Kind, path: String },
}

/// One immutable query's matches and direct counts; Arc records share their metadata.
#[derive(Default)]
pub struct Matches {
    /// Source-ordered books matching both scope and literal text.
    pub records: Vec<Arc<Record>>,
    /// Number of scoped metadata hits, including matching descendant branches without direct cards.
    pub matched: usize,
    /// Exact API links count unique matching books, not display-name equality.
    pub routes: BTreeMap<String, u64>,
    /// Normalized available representation names.
    pub formats: BTreeMap<String, u64>,
    /// Exact verified half-star score counts.
    pub ratings: BTreeMap<Rating, u64>,
    /// Exact tags, not subtree sums.
    pub tags: BTreeMap<Path, u64>,
    /// Immediate branch visibility is derived once from matched metadata.
    pub tag_branches: BTreeSet<Path>,
    /// API-declared category branch keys with matching books beneath them.
    pub category_branches: BTreeSet<String>,
    /// False requires an explicit coverage notice and suppresses successful no-match claims.
    pub complete: bool,
    bytes: usize,
}

struct Owner(Arc<AtomicBool>);
impl Drop for Owner {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Relaxed);
    }
}

fn paths(record: &Record) -> BTreeSet<Path> {
    record
        .search
        .members
        .iter()
        .filter(|member| member.kind == "tags" && record.tags.contains(&member.name))
        .filter_map(|member| Path::from_tag(&member.name).ok())
        .collect()
}

fn within(record: &Record, scope: &Scope, tags: &BTreeSet<Path>) -> bool {
    match scope {
        Scope::Exact => true,
        Scope::Tag(path) => {
            path.segments().is_empty() || tags.iter().any(|tag| tag.starts_with(path))
        }
        Scope::Category { kind, path } => {
            if *kind == Kind::Formats {
                return !record.formats.is_empty();
            }
            if *kind == Kind::Rating {
                return record.rating.is_some_and(Rating::rated);
            }
            let prefix = path
                .strip_prefix(kind.key())
                .unwrap_or_default()
                .trim_start_matches('.');
            record.search.members.iter().any(|member| {
                member.kind == kind.key()
                    && (prefix.is_empty()
                        || member
                            .name
                            .split('.')
                            .zip(prefix.split('.'))
                            .all(|(a, b)| a == b)
                            && member.name.split('.').count() >= prefix.split('.').count())
            })
        }
    }
}

fn bump(map: &mut BTreeMap<String, u64>, value: &str, bytes: &mut usize) {
    match map.entry(value.to_owned()) {
        std::collections::btree_map::Entry::Occupied(mut entry) => *entry.get_mut() += 1,
        std::collections::btree_map::Entry::Vacant(entry) => {
            *bytes += value.len();
            entry.insert(1);
        }
    }
}

fn summarize(
    output: &mut Matches,
    record: &Record,
    paths: BTreeSet<Path>,
    retained: usize,
) -> Result<(), Error> {
    let mut seen = BTreeSet::new();
    for member in &record.search.members {
        if seen.insert(&member.url) {
            bump(&mut output.routes, &member.url, &mut output.bytes);
        }
        let mut branch = member.kind.clone();
        for segment in member.name.split('.') {
            if segment.is_empty() {
                break;
            }
            branch.push('.');
            branch.push_str(segment);
            if output.category_branches.insert(branch.clone()) {
                output.bytes += branch.len();
            }
        }
    }
    for format in &record.formats {
        bump(&mut output.formats, &format.name, &mut output.bytes);
    }
    if let Some(rating) = record.rating {
        *output.ratings.entry(rating).or_default() += 1;
    }
    for path in paths {
        if !output.tags.contains_key(&path) {
            output.bytes += path.segments().iter().map(String::len).sum::<usize>();
        }
        *output.tags.entry(path.clone()).or_default() += 1;
        let mut branch = Some(path);
        while let Some(path) = branch {
            if output.tag_branches.insert(path.clone()) {
                output.bytes += path.segments().iter().map(String::len).sum::<usize>();
            }
            branch = path.parent();
        }
    }
    if retained.saturating_add(output.bytes) > 134_217_728 {
        return Err(Error::ScopeLimit);
    }
    Ok(())
}

/// Scan bounded blocking batches with cancellation checks between records.
/// Query edits drop this owner, not the independently retained candidate loader.
///
/// # Errors
/// Reports cancellation, query/scope bounds and worker failure. Never submits text to Calibre.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub async fn find(
    page: Arc<Page>,
    scope: Scope,
    query: &str,
    retained: usize,
) -> Result<Arc<Matches>, Error> {
    #[cfg(feature = "perf_metrics")]
    let started = std::time::Instant::now();
    if query.len() > 16_384 {
        return Err(Error::ScopeLimit);
    }
    let query: Arc<str> = Arc::from(query);
    let owner = Owner(Arc::new(AtomicBool::new(true)));
    let mut output = Matches {
        records: Vec::with_capacity(page.records.len().min(256)),
        complete: true,
        ..Matches::default()
    };
    for start in (0..page.records.len()).step_by(256) {
        let permit = WORK.acquire().await.map_err(|_| Error::SourceChanged)?;
        let current = Arc::clone(&owner.0);
        let page = Arc::clone(&page);
        let query = Arc::clone(&query);
        let scope = scope.clone();
        output = tokio::task::spawn_blocking(move || {
            let _permit = permit;
            for record in page.records.iter().skip(start).take(256) {
                if !current.load(Ordering::Relaxed) {
                    return Err(Error::SourceChanged);
                }
                if !matches!(scope, Scope::Exact) {
                    output.complete &= record.search.memberships_complete;
                }
                let paths = paths(record);
                if !within(record, &scope, &paths) {
                    continue;
                }
                output.complete &= record.search.complete;
                if record.search.matches(&query) {
                    output.matched += 1;
                    let direct = match &scope {
                        Scope::Exact => true,
                        Scope::Category { .. } => false,
                        Scope::Tag(path) => {
                            (path.segments().is_empty() && record.tags.is_empty())
                                || paths.contains(path)
                        }
                    };
                    summarize(&mut output, record, paths, retained)?;
                    if direct {
                        output.records.push(Arc::clone(record));
                    }
                }
            }
            Ok(output)
        })
        .await
        .map_err(|_| Error::Compatibility)??;
    }
    drop(owner);
    #[cfg(feature = "perf_metrics")]
    crate::perf_metrics::record(crate::perf_metrics::Event::CalibreSearch {
        phase: "matched",
        operation: page.request,
        records: output.matched,
        bytes: output.bytes,
        duration_us: u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX),
        complete: output.complete,
    });
    Ok(Arc::new(output))
}
