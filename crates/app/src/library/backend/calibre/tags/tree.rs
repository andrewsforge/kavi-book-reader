//! Typed virtual paths and an immutable tag-only index, never a filesystem catalogue.

use super::super::{error::Error, source::Source};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Segment boundaries distinguish a literal slash/dot from hierarchy separators.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Path(Vec<String>);

impl Path {
    /// Recognize our canonical cursor without reserving arbitrary physical folder-name prefixes.
    #[must_use]
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn is_cursor(value: &str) -> bool {
        if value.len() > 65_536 {
            return false;
        }
        let Some(data) = value.strip_prefix("calibre-tags:") else {
            return false;
        };
        let Ok((owner, _)): Result<(String, Self), _> = serde_json::from_str(data) else {
            return false;
        };
        let Ok(source) = Source::parse(&owner) else {
            return false;
        };
        Self::decode(value, &source)
            .and_then(|path| path.encode(&source))
            .is_ok_and(|canonical| canonical == value)
    }

    /// Split only well-formed dotted tags, preserving original spelling and spaces.
    ///
    /// # Errors
    /// Rejects oversized/empty/NUL-bearing names and excessive hierarchy depth.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn from_tag(tag: &str) -> Result<Self, Error> {
        if tag.is_empty() || tag.len() > 8192 || tag.contains('\0') {
            return Err(Error::Compatibility);
        }
        let split: Vec<_> = tag.split('.').collect();
        let literal = split.iter().any(|part| part.is_empty());
        if split.len() > 64 && !literal {
            return Err(Error::Compatibility);
        }
        let segments = if literal {
            vec![tag.to_owned()]
        } else {
            split.into_iter().map(str::to_owned).collect()
        };
        Ok(Self(segments))
    }

    /// Recover only this source's encoded segment list; empty means its root.
    ///
    /// # Errors
    /// Rejects a foreign source, invalid encoding or malformed saved segments.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn decode(value: &str, source: &Source) -> Result<Self, Error> {
        if value.is_empty() {
            return Ok(Self::default());
        }
        if value.len() > 65_536 {
            return Err(Error::Address);
        }
        let data = value.strip_prefix("calibre-tags:").ok_or(Error::Address)?;
        let (owner, path): (String, Self) =
            serde_json::from_str(data).map_err(|_| Error::Address)?;
        if owner != source.locator()
            || path.0.len() > 64
            || path
                .0
                .iter()
                .any(|part| part.is_empty() || part.len() > 8192 || part.contains('\0'))
        {
            return Err(Error::Address);
        }
        Ok(path)
    }

    /// Serialize source plus exact segments in the existing per-library folder-position record.
    ///
    /// # Errors
    /// Reports serialization/size failure, never inventing a filesystem path.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn encode(&self, source: &Source) -> Result<String, Error> {
        if self.0.is_empty() {
            return Ok(String::new());
        }
        let data = serde_json::to_string(&(source.locator(), self)).map_err(|_| Error::Address)?;
        if data.len() > 65_522 {
            return Err(Error::Address);
        }
        Ok(format!("calibre-tags:{data}"))
    }

    /// Display-only breadcrumb segments; never a search query or card key.
    #[must_use]
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn segments(&self) -> &[String] {
        &self.0
    }

    /// Compare exact hierarchy segments, never a raw textual tag prefix.
    #[must_use]
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn starts_with(&self, ancestor: &Self) -> bool {
        self.0.starts_with(&ancestor.0)
    }

    /// Parent navigation preserves literal punctuation inside each segment.
    #[must_use]
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn parent(&self) -> Option<Self> {
        (!self.0.is_empty()).then(|| Self(self.0[..self.0.len() - 1].to_vec()))
    }
}

/// A tag-bearing node or a synthetic ancestor. Counts are direct, never subtree sums.
pub struct Node {
    /// Original tag text, never reconstructed from a displayed breadcrumb.
    pub tag: Option<String>,
    /// Validated exact-tag membership route; synthetic ancestors have none.
    pub url: Option<String>,
    /// Unique directly tagged books, not the sum of children.
    pub count: u64,
    /// Immediate child segments mapped to typed paths.
    pub children: BTreeMap<String, Path>,
}

/// Complete tag metadata only, with bounded nodes and path bytes, scoped by the UI account owner.
pub struct Tree {
    nodes: BTreeMap<Path, Node>,
}

impl Tree {
    /// Apply exact removed-book tag memberships to this retained index, pruning empty ancestors.
    /// No catalogue/network scan is required; cost is one bounded traversal of retained tags.
    ///
    /// # Errors
    /// Rejects an inconsistent retained count rather than fabricating a new server value.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn without(
        &self,
        records: &[std::sync::Arc<super::super::metadata::Record>],
    ) -> Result<Self, Error> {
        let mut counts = BTreeMap::<&str, u64>::new();
        for record in records {
            let tags = record
                .tags
                .iter()
                .map(String::as_str)
                .collect::<std::collections::BTreeSet<_>>();
            for tag in tags {
                *counts.entry(tag).or_default() += 1;
            }
        }
        let mut items = Vec::with_capacity(self.nodes.len());
        for node in self.nodes.values() {
            if let (Some(tag), Some(url)) = (&node.tag, &node.url) {
                let count = node
                    .count
                    .checked_sub(counts.get(tag.as_str()).copied().unwrap_or(0))
                    .ok_or(Error::Compatibility)?;
                if count > 0 {
                    items.push((tag.clone(), count, url.clone()));
                }
            }
        }
        Self::build(items)
    }

    /// Build in a bounded blocking worker, O(total tag depth * log(nodes)); no book walk.
    ///
    /// # Errors
    /// Rejects contradictory tags/counts and excessive node/path allocation.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(super) fn build(items: Vec<(String, u64, String)>) -> Result<Self, Error> {
        let mut nodes = BTreeMap::new();
        nodes.insert(
            Path::default(),
            Node {
                tag: None,
                url: None,
                count: 0,
                children: BTreeMap::new(),
            },
        );
        let mut allocated = 0_usize;
        for (tag, count, url) in items {
            let path = Path::from_tag(&tag)?;
            for depth in 1..=path.0.len() {
                let child = Path(path.0[..depth].to_vec());
                if !nodes.contains_key(&child) {
                    allocated =
                        allocated.saturating_add(child.0.iter().map(String::len).sum::<usize>());
                    if nodes.len() >= 32_768 || allocated > 8_388_608 {
                        return Err(Error::Compatibility);
                    }
                    nodes.insert(
                        child.clone(),
                        Node {
                            tag: None,
                            url: None,
                            count: 0,
                            children: BTreeMap::new(),
                        },
                    );
                }
                let parent = Path(path.0[..depth - 1].to_vec());
                let node = nodes.get_mut(&parent).ok_or(Error::Compatibility)?;
                node.children.insert(path.0[depth - 1].clone(), child);
            }
            let node = nodes.get_mut(&path).ok_or(Error::Compatibility)?;
            if node.tag.is_some() {
                return Err(Error::Compatibility);
            }
            node.tag = Some(tag);
            node.url = Some(url);
            node.count = count;
        }
        Ok(Self { nodes })
    }

    /// Resolve only an enumerated folder; absence is not an empty successful query.
    #[must_use]
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn node(&self, path: &Path) -> Option<&Node> {
        self.nodes.get(path)
    }
}
