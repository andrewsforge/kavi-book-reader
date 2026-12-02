//! Query-independent permission gate for the complete global Read list.

use super::super::{verify, Owner as CardOwner, Verified};
use crate::{
    history,
    library::{
        backend::calibre::{error::Error, identity::Locator, metadata::search::cache::Prepared},
        calibre_catalogue::{self, Revision},
        BookEntry,
    },
    settings::LibraryDef,
};
use futures_util::{stream, StreamExt};
use std::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering},
    Arc,
};

static OPERATIONS: AtomicU64 = AtomicU64::new(1);
static DISK: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);
struct DiskOwner(Arc<AtomicBool>);
impl Drop for DiskOwner {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Relaxed);
    }
}

#[derive(Clone, PartialEq)]
pub(super) struct Owner {
    pub cards: Arc<Vec<BookEntry>>,
    pub sources: Vec<(LibraryDef, Revision)>,
    pub retry: u64,
}

impl Owner {
    pub(super) fn deletion_only(&self, now: &Self) -> bool {
        if self.sources != now.sources || self.retry != now.retry {
            return false;
        }
        self.cards
            .iter()
            .filter(|card| !calibre_catalogue::deletion::contains(&card.path))
            .eq(now.cards.iter())
    }
    pub(super) fn current(&self) -> bool {
        self.sources.iter().all(|(source, revision)| {
            !revision.changing && calibre_catalogue::revision(source.id) == *revision
        })
    }
}

pub(super) struct Row {
    pub card: BookEntry,
    pub fields: Prepared,
    pub permission: Option<(LibraryDef, Arc<Verified>)>,
}

pub(super) struct Snapshot {
    pub rows: Vec<Arc<Row>>,
    pub operation: u64,
}
impl PartialEq for Snapshot {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}

pub(super) async fn load(owner: &Owner) -> Result<Arc<Snapshot>, Error> {
    #[cfg(feature = "perf_metrics")]
    let started = std::time::Instant::now();
    if !owner.current() {
        return Err(Error::Busy);
    }
    if owner.cards.len() > 100_000 {
        return Err(Error::ScopeLimit);
    }
    let fields = read_fields(Arc::clone(&owner.cards)).await?;
    let checks = stream::iter(
        owner
            .cards
            .iter()
            .enumerate()
            .map(|(index, card)| async move {
                if !crate::library::backend::calibre::is_locator(&card.path) {
                    return Ok((index, None));
                }
                let key = Locator::parse(&card.path)?;
                if calibre_catalogue::deletion::contains(&card.path) {
                    return Ok((index, None));
                }
                let Some((source, revision)) = owner
                    .sources
                    .iter()
                    .find(|(source, _)| source.uri == key.source.locator())
                else {
                    return Err(Error::SourceChanged);
                };
                let captured = CardOwner {
                    source: source.clone(),
                    revision: *revision,
                    path: card.path.clone(),
                    retry: owner.retry,
                };
                let result = verify(&captured).await;
                if calibre_catalogue::deletion::contains(&card.path) {
                    return Ok((index, None));
                }
                match result {
                    Ok(verified) => Ok((index, Some((source.clone(), verified)))),
                    Err(Error::Access | Error::Missing) => Ok((index, None)),
                    Err(error) => Err(error),
                }
            }),
    )
    .buffer_unordered(4);
    futures_util::pin_mut!(checks);
    let mut permissions = std::collections::BTreeMap::new();
    let mut bytes = fields.iter().map(|field| field.bytes).sum::<usize>();
    while let Some(result) = checks.next().await {
        let (index, permission) = result?;
        if let Some((_, verified)) = &permission {
            bytes = bytes
                .saturating_add(verified.record.retained_text_bytes())
                .saturating_add(verified.cached.retained_bytes());
            if bytes > 134_217_728 {
                return Err(Error::ScopeLimit);
            }
        }
        permissions.insert(index, permission);
    }
    if !owner.current() {
        return Err(Error::SourceChanged);
    }
    let mut rows = Vec::with_capacity(owner.cards.len());
    for (index, fields) in fields.into_iter().enumerate() {
        let card = &owner.cards[index];
        let permission = permissions.remove(&index).flatten();
        if crate::library::backend::calibre::is_locator(&card.path) && permission.is_none() {
            continue;
        }
        rows.push(Arc::new(Row {
            card: card.clone(),
            fields,
            permission,
        }));
    }
    let operation = OPERATIONS.fetch_add(1, Ordering::Relaxed);
    #[cfg(feature = "perf_metrics")]
    crate::perf_metrics::record(crate::perf_metrics::Event::CalibreSearch {
        phase: "read_access",
        operation,
        records: rows.len(),
        bytes,
        duration_us: u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX),
        complete: true,
    });
    Ok(Arc::new(Snapshot { rows, operation }))
}

async fn read_fields(cards: Arc<Vec<BookEntry>>) -> Result<Vec<Prepared>, Error> {
    let permit = DISK.acquire().await.map_err(|_| Error::Busy)?;
    let disk_owner = DiskOwner(Arc::new(AtomicBool::new(true)));
    let current = Arc::clone(&disk_owner.0);
    // Read before authorization: replies may enrich the next snapshot, never replace local matching.
    let fields = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        history::calibre::search_fields(&cards, || !current.load(Ordering::Relaxed))
    })
    .await
    .map_err(|_| Error::Storage)??;
    drop(disk_owner);
    Ok(fields)
}
