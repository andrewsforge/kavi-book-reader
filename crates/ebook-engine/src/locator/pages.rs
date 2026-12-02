//! Finalized pages located by native source addresses.

use crate::paginate::Page;
use crate::source::{Address, Scope};

use crate::source::SourceRange;
use std::collections::BTreeMap;

/// Compact native page catalogue shared by navigation and read-only lookup.
/// Only newly finalized page ranges are appended; no rendered HTML is retained.
#[derive(Default)]
pub struct Catalogue {
    body: Vec<(SourceRange, usize)>,
    notes: BTreeMap<u32, Vec<(SourceRange, usize, usize, usize)>>,
    count: usize,
    eof: bool,
}

impl Catalogue {
    /// Append the unseen suffix of allocation-ordered pages and verified EOF.
    /// The caller retains one cursor; published page records never change.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn extend(&mut self, pages: &[Page], eof: bool) {
        for (page, record) in pages.iter().enumerate().skip(self.count) {
            if !record.body.is_empty() {
                self.body.push((record.source, page));
            }
            for (slot, fragment) in record.notes.iter().enumerate() {
                if let Some(range) = fragment.source {
                    self.notes.entry(fragment.note).or_default().push((
                        range,
                        page,
                        slot,
                        fragment.occurrence.0,
                    ));
                }
            }
        }
        self.count = pages.len();
        self.eof = eof;
    }

    /// Locate an address in the finalized prefix, in logarithmic body lookup time.
    /// A note selects its earliest actual footer occurrence, including tail pages.
    /// `None` means pending, or undisplayed note content after EOF. Body EOF
    /// preserves the existing last-page clamp, including a footer-only last page.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    #[must_use]
    pub fn page(&self, address: Address) -> Option<usize> {
        if let Scope::Note(note) = address.scope {
            return self
                .notes
                .get(&note)?
                .iter()
                .find_map(|(range, page, _, _)| {
                    (range.start <= address && address < range.end).then_some(*page)
                });
        }
        let (last, _) = self.body.last()?;
        if address >= last.end {
            return self.eof.then(|| self.count.saturating_sub(1));
        }
        let after = self
            .body
            .partition_point(|(range, _)| range.start <= address);
        self.body
            .get(after.saturating_sub(1))
            .map(|(_, page)| *page)
    }

    /// Earliest footer slot containing this original scalar. An origin may
    /// retain its captured occurrence instead of selecting an earlier copy.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    #[must_use]
    pub fn destination(
        &self,
        address: Address,
        occurrence: Option<usize>,
    ) -> Option<(usize, usize)> {
        if let Scope::Note(note) = address.scope {
            return self
                .notes
                .get(&note)?
                .iter()
                .find_map(|(range, page, slot, shown)| {
                    (occurrence.is_none_or(|wanted| wanted == *shown)
                        && range.start <= address
                        && address < range.end)
                        .then_some((*page, *slot))
                });
        }
        self.page(address).map(|page| (page, 0))
    }

    /// Whether the cursor has verified the whole source and all note carry.
    /// The logical-trace configuration instruments this otherwise const accessor.
    #[cfg(all(debug_assertions, feature = "trace_logs"))]
    #[tracing::instrument(skip_all)]
    #[must_use]
    pub fn complete(&self) -> bool {
        self.eof
    }

    /// Whether the cursor has verified the whole source and all note carry.
    #[cfg(not(all(debug_assertions, feature = "trace_logs")))]
    #[must_use]
    pub const fn complete(&self) -> bool {
        self.eof
    }
}

/// The finalized page presenting a body address.
///
/// Footer-only pages present no body and are never selected. `None` means the
/// address lies past the finalized prefix; after verified EOF (`eof`), such an
/// address selects the last page. Pages must be in allocation order.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
#[must_use]
pub fn page_of(pages: &[Page], address: Address, eof: bool) -> Option<usize> {
    if address.scope != Scope::Body {
        return None;
    }
    let body = |page: &Page| !page.body.is_empty();
    let last = pages.iter().rposition(body)?;
    if address >= pages[last].source.end {
        return eof.then(|| pages.len() - 1);
    }
    // The last body page starting at or before the address.
    let after = pages.partition_point(|page| page.source.start <= address);
    let found = pages[..after].iter().rposition(body);
    Some(found.unwrap_or_else(|| pages.iter().position(body).unwrap_or(0)))
}
