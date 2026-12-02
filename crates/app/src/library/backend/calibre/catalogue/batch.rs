//! Adaptive bounded metadata batches; only an explicit transfer-size refusal permits splitting.

use super::{Error, RawRecord, Record, Session, Source};
use std::{
    collections::BTreeMap,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};
use tokio::sync::Semaphore;

static MAPPING: Semaphore = Semaphore::const_new(2);

struct Owner(Arc<AtomicBool>);
impl Drop for Owner {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Relaxed);
    }
}

pub(super) async fn load(
    session: &mut Session,
    source: &Source,
    library: u32,
    request: u64,
    ids: &[u64],
    labels: &mut Option<Arc<super::languages::Labels>>,
) -> Result<BTreeMap<u64, Option<Arc<Record>>>, Error> {
    let mut batches = vec![ids.to_vec()];
    let mut output = BTreeMap::new();
    while let Some(mut batch) = batches.pop() {
        let mut url = session.endpoint(&["ajax", "books", source.library()])?;
        let names = batch
            .iter()
            .map(u64::to_string)
            .collect::<Vec<_>>()
            .join(",");
        url.query_pairs_mut()
            .append_pair("ids", &names)
            .append_pair("category_urls", "true");
        let raw: Result<BTreeMap<String, RawRecord>, Error> = session.json(url, 2_097_152).await;
        let raw = match raw {
            Err(Error::ResponseTooLarge) if batch.len() > 1 => {
                #[cfg(feature = "perf_metrics")]
                crate::perf_metrics::record(crate::perf_metrics::Event::CalibreSearch {
                    phase: "batch_split",
                    operation: request,
                    records: batch.len(),
                    bytes: 0,
                    duration_us: 0,
                    complete: false,
                });
                let right = batch.split_off(batch.len() / 2);
                batches.push(right);
                batches.push(batch);
                continue;
            }
            value => value?,
        };
        if raw.len() > batch.len()
            || raw.keys().any(|key| {
                key.parse::<u64>()
                    .ok()
                    .is_none_or(|id| !batch.contains(&id))
            })
        {
            return Err(Error::Compatibility);
        }
        if labels.is_none()
            && raw
                .values()
                .filter_map(|value| value.0.as_ref())
                .any(super::super::metadata::RawBook::has_languages)
        {
            let names = match super::languages::load(session, source).await {
                Err(
                    Error::Missing
                    | Error::Compatibility
                    | Error::ResponseTooLarge
                    | Error::Server
                    | Error::Access
                    | Error::Redirect,
                ) => super::languages::Labels::new(),
                result => result?,
            };
            *labels = Some(Arc::new(names));
        }
        let names = labels.clone();
        let permit = MAPPING.acquire().await.map_err(|_| Error::SourceChanged)?;
        let owner = Owner(Arc::new(AtomicBool::new(true)));
        let current = Arc::clone(&owner.0);
        let transport = session.fork();
        let source = source.clone();
        let mapped = tokio::task::spawn_blocking(move || {
            let _permit = permit; // The bounded worker retains its slot if the UI waiter is cancelled.
            let mut raw = raw;
            let mut mapped = BTreeMap::new();
            for id in batch {
                if !current.load(Ordering::Relaxed) {
                    return Err(Error::SourceChanged);
                }
                let value = raw
                    .remove(&id.to_string())
                    .and_then(|raw| raw.0)
                    .and_then(|raw| {
                        super::super::metadata::record(
                            &raw, id, &source, &transport, library, request,
                        )
                        .ok()
                    })
                    .map(|mut record| {
                        record.apply_language_names(names.as_deref());
                        Arc::new(record)
                    });
                mapped.insert(id, value);
            }
            Ok(mapped)
        })
        .await
        .map_err(|_| Error::Compatibility)??;
        drop(owner);
        output.extend(mapped);
    }
    Ok(output)
}
