//! Incremental native contents mapping over finalized source ranges.

use super::pages::Catalogue;
use crate::dom::TocEntry;
use crate::paginate::Page;
use crate::source::{Address, Scope, SourceIndex, SourceRange};
use std::collections::{BTreeMap, BTreeSet};

/// Native target descriptor: exact source boundary and annotated semantic node.
#[derive(Clone, Copy)]
pub struct Target {
    /// Original source range, never a browser-derived anchor position.
    pub range: SourceRange,
    /// `data-kavi-node` identity for browser scroll presentation only.
    pub node: usize,
}

/// Resolve IDs through the normalized index, fragment before path.
/// Unknown or unaddressable IDs return `None`; no source DOM is scanned.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
#[must_use]
pub fn target(index: &SourceIndex, href: &str) -> Option<Target> {
    let node = if let Some((path, fragment)) = href.split_once('#') {
        index.ids.get(fragment).or_else(|| index.ids.get(path))
    } else {
        index.ids.get(href)
    }?;
    Some(Target {
        range: index.target(href)?,
        node: *node,
    })
}

/// Pending contents targets ordered by source address. Each resolved link is
/// removed once and emitted once, rather than remapped during ordinary turns.
#[derive(Default)]
pub struct Contents {
    pending: BTreeMap<Address, Vec<String>>,
    examined: usize,
}

impl Contents {
    /// Bind unique TOC links to the same source index used for navigation.
    /// Unknown links stay unknown and are never assigned a fabricated page.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    #[must_use]
    pub fn new(index: &SourceIndex, entries: &[TocEntry]) -> Self {
        let mut result = Self::default();
        let mut seen = BTreeSet::new();
        for entry in entries {
            if seen.insert(entry.href.as_str()) {
                if let Some(range) = index.target(&entry.href) {
                    result
                        .pending
                        .entry(range.start)
                        .or_default()
                        .push(entry.href.clone());
                }
            }
        }
        result
    }

    /// Associate only newly finalized pages with pending targets.
    /// Returns zero-based page deltas; a link never reappears after resolution.
    /// Cost is proportional to new pages and newly resolved links, apart from
    /// logarithmic ordered-map operations. EOF clamps remaining body targets.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn advance(
        &mut self,
        pages: &[Page],
        eof: bool,
        catalogue: &Catalogue,
    ) -> BTreeMap<String, usize> {
        let mut updates = BTreeMap::new();
        for record in pages.iter().skip(self.examined) {
            if !record.body.is_empty() {
                while self.pending.first_key_value().is_some_and(|(point, _)| {
                    point.scope == Scope::Body && *point < record.source.end
                }) {
                    if let Some((point, links)) = self.pending.pop_first() {
                        let Some(located) = catalogue.page(point) else {
                            self.pending.insert(point, links);
                            break;
                        };
                        for link in links {
                            updates.insert(link, located);
                        }
                    }
                }
            }
            for fragment in &record.notes {
                if let Some(range) = fragment.source {
                    let keys: Vec<Address> = self
                        .pending
                        .range(range.start..)
                        .take_while(|(point, _)| **point < range.end)
                        .map(|(point, _)| *point)
                        .collect();
                    for point in keys {
                        if let Some(located) = catalogue.page(point) {
                            if let Some(links) = self.pending.remove(&point) {
                                for link in links {
                                    updates.insert(link, located);
                                }
                            }
                        }
                    }
                }
            }
        }
        self.examined = pages.len();
        if eof && !pages.is_empty() {
            while self
                .pending
                .first_key_value()
                .is_some_and(|(point, _)| point.scope == Scope::Body)
            {
                if let Some((point, links)) = self.pending.pop_first() {
                    let Some(located) = catalogue.page(point) else {
                        self.pending.insert(point, links);
                        break;
                    };
                    for link in links {
                        updates.insert(link, located);
                    }
                }
            }
        }
        updates
    }
}
