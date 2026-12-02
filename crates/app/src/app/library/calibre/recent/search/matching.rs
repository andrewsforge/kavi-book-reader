//! Cancelable local matching over the settled permission-gated Read snapshot.

use super::gate::Snapshot;
use crate::library::backend::calibre::error::Error;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use tokio::sync::Semaphore;

static MATCHING: Semaphore = Semaphore::const_new(2);
struct Owner(Arc<AtomicBool>);
impl Drop for Owner {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Relaxed);
    }
}

pub(super) struct Matches {
    pub indices: Vec<usize>,
    pub complete: bool,
}

pub(super) async fn find(snapshot: Arc<Snapshot>, query: String) -> Result<Arc<Matches>, Error> {
    if query.len() > 16_384 {
        return Err(Error::ScopeLimit);
    }
    #[cfg(feature = "perf_metrics")]
    let started = std::time::Instant::now();
    let permit = MATCHING.acquire().await.map_err(|_| Error::Busy)?;
    let owner = Owner(Arc::new(AtomicBool::new(true)));
    let current = Arc::clone(&owner.0);
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        let mut output = Matches {
            indices: Vec::with_capacity(snapshot.rows.len().min(256)),
            complete: true,
        };
        for (index, row) in snapshot.rows.iter().enumerate() {
            if !current.load(Ordering::Relaxed) {
                return Err(Error::SourceChanged);
            }
            output.complete &= row.fields.complete || row.permission.is_none();
            if row.fields.matches(&query) {
                output.indices.push(index);
            }
        }
        #[cfg(feature = "perf_metrics")]
        crate::perf_metrics::record(crate::perf_metrics::Event::CalibreSearch {
            phase: "read_matched",
            operation: snapshot.operation,
            records: output.indices.len(),
            bytes: 0,
            duration_us: u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX),
            complete: output.complete,
        });
        Ok(Arc::new(output))
    })
    .await
    .map_err(|_| Error::Compatibility)?
}
