//! Legacy saved-position restoration over native addresses.
//!
//! History keeps the one-based page, the case-preserving text anchor and the
//! layout signature. A signature equal to the current one restores the saved
//! page; otherwise the anchor selects the matching page nearest to the saved
//! one, the earlier source winning a tie; otherwise the saved page is used,
//! clamped only after EOF proves the final page count. An anchor shorter than
//! 12 scalars is ignored and at most 300 scalars are matched, overlapping
//! matches included.

use super::pages::page_of;
use crate::html::page::ecma_space;
use crate::paginate::Page;
use crate::source::{Address, Scope, SourceIndex};

/// Minimum anchor length, in scalars, that may select a page.
pub const MIN_ANCHOR: usize = 12;
/// Maximum matched anchor prefix, in scalars.
pub const MAX_ANCHOR: usize = 300;

/// Which rule selected the restored page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Via {
    /// The verified signature equals the saved one.
    Signature,
    /// The saved anchor matched on the selected page.
    Anchor,
    /// The saved page number, clamped after EOF when needed.
    Page,
}

/// Outcome for the current finalized prefix.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    /// More pages, or the verified signature, are required.
    Pending,
    /// The zero-based page to present and the rule that selected it.
    Page(usize, Via),
}

/// One saved position and its anchor matches in the loaded source.
pub struct Restore {
    hint: usize,
    probe: Vec<char>,
    signature: Option<String>,
    matches: Option<Vec<Address>>,
}

fn collapse(text: &str, limit: usize) -> Vec<char> {
    let mut out = Vec::new();
    let mut space = false;
    for ch in text.chars() {
        if ecma_space(ch) {
            space = !out.is_empty();
            continue;
        }
        if out.len() >= limit {
            break;
        }
        if space {
            out.push(' ');
            space = false;
            if out.len() >= limit {
                break;
            }
        }
        out.push(ch);
    }
    out
}

impl Restore {
    /// Capture a saved position: one-based page, anchor and signature.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    #[must_use]
    pub fn new(page: u32, anchor: Option<&str>, signature: Option<&str>) -> Self {
        let probe = anchor.map_or_else(Vec::new, |anchor| collapse(anchor, MAX_ANCHOR));
        Self {
            hint: (page.max(1) - 1) as usize,
            probe: if probe.len() >= MIN_ANCHOR {
                probe
            } else {
                Vec::new()
            },
            signature: signature.map(str::to_owned),
            matches: None,
        }
    }

    /// Zero-based saved page.
    #[must_use]
    pub const fn hint(&self) -> usize {
        self.hint
    }

    /// Decide against the finalized prefix. `key` is the current layout key;
    /// `signature` is the current full signature, known only after EOF.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn decide(
        &mut self,
        index: &SourceIndex,
        pages: &[Page],
        eof: bool,
        key: Option<&str>,
        signature: Option<&str>,
    ) -> Decision {
        let count = pages.len();
        let hint = self.hint;
        let numeric = move |via| {
            if hint < count {
                Decision::Page(hint, via)
            } else if eof && count > 0 {
                Decision::Page(count - 1, via)
            } else {
                Decision::Pending
            }
        };
        if self.probe.is_empty() {
            return numeric(Via::Page);
        }
        if hint < count && self.on_page(index, &pages[hint]) {
            return Decision::Page(hint, Via::Anchor);
        }
        let comparable = match (&self.signature, key) {
            (Some(saved), Some(key)) => saved
                .rsplit_once('|')
                .is_some_and(|(saved_key, _)| saved_key == key),
            _ => false,
        };
        if comparable {
            if !eof {
                return Decision::Pending;
            }
            if signature.is_some() && self.signature.as_deref() == signature {
                return numeric(Via::Signature);
            }
        }
        let probe = &self.probe;
        let matches = self.matches.get_or_insert_with(|| scan(index, probe));
        let mut best: Option<(usize, usize)> = None;
        for address in matches.iter() {
            let Some(page) = page_of(pages, *address, eof) else {
                // Later matches lie on later, not yet finalized pages.
                let bound = count.saturating_sub(hint);
                return match best {
                    Some((page, distance)) if distance <= bound && count > hint => {
                        Decision::Page(page, Via::Anchor)
                    }
                    _ => Decision::Pending,
                };
            };
            let distance = page.abs_diff(hint);
            if best.is_none_or(|(_, old)| distance < old) {
                best = Some((page, distance));
            }
        }
        match best {
            Some((page, _)) => Decision::Page(page, Via::Anchor),
            None => numeric(Via::Page),
        }
    }

    /// Whether the probe occurs in the page's visible body text.
    fn on_page(&self, index: &SourceIndex, page: &Page) -> bool {
        let mut text = String::new();
        for fragment in &page.body {
            if let (Some(start), Some(end)) = (
                index.text_offset(fragment.source.start),
                index.text_offset(fragment.source.end),
            ) {
                text.push_str(index.text.get(start..end).unwrap_or_default());
            }
        }
        let chars = collapse(&text, usize::MAX);
        chars
            .windows(self.probe.len())
            .any(|window| window == self.probe.as_slice())
    }
}

/// Overlapping anchor matches over the collapsed body text, by the address of
/// each match's first scalar, in source order.
fn scan(index: &SourceIndex, probe: &[char]) -> Vec<Address> {
    let mut prefix = vec![0_usize; probe.len()];
    let mut k = 0;
    for i in 1..probe.len() {
        while k > 0 && probe[i] != probe[k] {
            k = prefix[k - 1];
        }
        if probe[i] == probe[k] {
            k += 1;
        }
        prefix[i] = k;
    }
    let mut kmp = Kmp {
        probe,
        prefix,
        starts: vec![(0_usize, 0_usize); probe.len()],
        consumed: 0,
        matched: 0,
        positions: Vec::new(),
    };
    let mut pending: Option<(usize, usize)> = None;
    for (block, record) in index.blocks.iter().enumerate() {
        if record.scope != Scope::Body {
            break;
        }
        let Some(text) = index.text.get(record.text.clone()) else {
            continue;
        };
        for (offset, ch) in text.char_indices() {
            let at = (block, record.text.start + offset);
            if ecma_space(ch) {
                pending.get_or_insert(at);
                continue;
            }
            if let Some(space) = pending.take() {
                if kmp.consumed > 0 {
                    kmp.push(' ', space);
                }
            }
            kmp.push(ch, at);
        }
    }
    let mut found = Vec::with_capacity(kmp.positions.len());
    for (block, offset) in kmp.positions {
        if let Some(address) = index.text_address(block, offset, false) {
            found.push(address);
        }
    }
    found
}

/// Streaming overlapping matcher that remembers each scalar's source position.
struct Kmp<'p> {
    probe: &'p [char],
    prefix: Vec<usize>,
    starts: Vec<(usize, usize)>,
    consumed: usize,
    matched: usize,
    positions: Vec<(usize, usize)>,
}

impl Kmp<'_> {
    fn push(&mut self, ch: char, at: (usize, usize)) {
        let length = self.probe.len();
        self.starts[self.consumed % length] = at;
        self.consumed += 1;
        while self.matched > 0 && ch != self.probe[self.matched] {
            self.matched = self.prefix[self.matched - 1];
        }
        if ch == self.probe[self.matched] {
            self.matched += 1;
        }
        if self.matched == length {
            self.positions
                .push(self.starts[(self.consumed - length) % length]);
            self.matched = self.prefix[self.matched - 1];
        }
    }
}
