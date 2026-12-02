//! Source-lifecycle-driven global Recent reads and current-locator reconciliation.

use crate::{library, settings};
use dioxus::prelude::*;

fn reading_recent(
    libraries: &[settings::LibraryDef],
    include_calibre: bool,
) -> Vec<library::BookEntry> {
    let mut entries = library::cached_recent();
    if include_calibre {
        entries.extend(crate::history::calibre::recent(libraries));
    }
    entries.sort_by_key(|entry| std::cmp::Reverse(entry.last_open));
    entries
}

#[allow(
    clippy::future_not_send,
    reason = "The App-owned Recent reply uses local signals; only disk work enters the blocking pool"
)]
pub(super) async fn load_recent(
    cfg: Signal<settings::Settings>,
    mut recent: Signal<Vec<library::BookEntry>>,
    include_calibre: bool,
) {
    let libraries = cfg.peek().libraries.clone(); // The disk worker owns one small configured-source snapshot.
    let Ok(generation) = crate::history::writer::deletion::generation() else {
        return;
    };
    let input = libraries.clone();
    let result = tokio::task::spawn_blocking(move || reading_recent(&input, include_calibre)).await;
    if cfg.peek().libraries != libraries {
        return;
    }
    match result {
        Ok(mut entries) => {
            if crate::history::writer::deletion::filter_read(&mut entries, generation).is_err() {
                return;
            }
            // An accepted open during disk I/O wins over the older snapshot.
            for card in recent
                .peek()
                .iter()
                .filter(|card| library::backend::calibre::is_locator(&card.path))
            {
                let Some(card) = configured(card, &libraries) else {
                    continue;
                };
                if let Some(slot) = entries.iter_mut().find(|entry| entry.path == card.path) {
                    if slot.last_open <= card.last_open {
                        *slot = card;
                    }
                } else {
                    entries.push(card);
                }
            }
            entries.sort_by_key(|entry| std::cmp::Reverse(entry.last_open));
            // The disk snapshot may predate a completed addressed deletion. A writer
            // fence outlives its durable receipt and filters only the removed identity.
            if let Err(error) = crate::history::writer::deletion::filter_recent(&mut entries) {
                #[cfg(all(debug_assertions, feature = "trace_logs"))]
                tracing::warn!(%error,"Recent deletion fence failed");
                #[cfg(not(all(debug_assertions, feature = "trace_logs")))]
                drop(error);
                return;
            }
            recent.set(entries);
        }
        Err(error) => {
            #[cfg(all(debug_assertions, feature = "trace_logs"))]
            tracing::warn!(%error, "Recent loading worker failed");
            #[cfg(not(all(debug_assertions, feature = "trace_logs")))]
            drop(error);
        }
    }
}

/// Map a saved/in-memory Calibre card only to its currently configured canonical source.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) fn configured(
    card: &library::BookEntry,
    definitions: &[settings::LibraryDef],
) -> Option<library::BookEntry> {
    let locator = library::backend::calibre::identity::Locator::parse(&card.path).ok()?;
    let root = locator.source.locator();
    let source = definitions.iter().find(|source| source.uri == root)?;
    let mut card = card.clone(); // The current Recent list owns this small metadata projection.
    card.library_id = source.id;
    Some(card)
}
