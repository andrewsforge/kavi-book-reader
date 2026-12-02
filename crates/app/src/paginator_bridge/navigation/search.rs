//! Source-owned matching and placement on the existing lookup channel.

mod control;
mod projection;
pub(super) use control::Control;

use crate::book_loader::ReflowBook;
use ebook_engine::{
    search::Session,
    source::{Address, SourceIndex},
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc,
};

#[derive(Default)]
pub(super) struct State {
    key: String,
    session: Option<Session>,
    complete: bool,
}

#[derive(Clone, Deserialize)]
pub(super) struct Origin {
    pub point: Option<[u64; 4]>,
    #[serde(default)]
    pub delta: usize,
    pub node: Option<usize>,
    pub child: Option<u32>,
    #[serde(default)]
    pub unit: usize,
    pub occurrence: Option<usize>,
}

#[derive(Deserialize)]
pub(super) struct Column {
    pub page: usize,
    pub map: Vec<[u64; 10]>,
}

impl State {
    pub(super) fn cancel(&mut self, key: &str) {
        if self.key == key {
            self.session = None;
            self.complete = false;
        }
    }

    pub(super) async fn scan(
        &mut self,
        key: String,
        query: &str,
        whole: bool,
        reflow: Arc<ReflowBook>,
        current: Arc<AtomicU64>,
    ) -> Result<Value, tokio::task::JoinError> {
        let Ok(serial) = key.parse::<u64>() else {
            return Ok(json!({"error":true}));
        };
        if current.load(Ordering::Relaxed) != serial {
            return Ok(json!({"cancelled":true}));
        }
        if self.key != key {
            self.key = key;
            self.session = Session::new(query, whole);
            self.complete = false;
        }
        if !self.complete {
            if let Some(mut session) = self.session.take() {
                #[cfg(feature = "perf_metrics")]
                let started = std::time::Instant::now();
                let worker_current = Arc::clone(&current);
                let (session, complete) = tokio::task::spawn_blocking(move || {
                    let complete = session.advance(&reflow.source.index, 32, &|| {
                        worker_current.load(Ordering::Relaxed) == serial
                    });
                    (session, complete)
                })
                .await?;
                #[cfg(feature = "perf_metrics")]
                crate::perf_metrics::record(crate::perf_metrics::Event::SearchBatch {
                    duration_us: started.elapsed().as_micros(),
                    matches: session.hits().len(),
                    complete,
                });
                if current.load(Ordering::Relaxed) != serial {
                    // Never resume a partially processed block after cancellation.
                    self.complete = false;
                    return Ok(json!({"cancelled":true}));
                }
                self.session = Some(session);
                self.complete = complete;
            }
        }
        Ok(
            json!({"scanned":self.complete||self.session.is_none(),"empty":self.session.is_none(),"count":self.session.as_ref().map_or(0, |session| session.hits().len())}),
        )
    }

    pub(super) fn place(
        &self,
        key: &str,
        index: &SourceIndex,
        catalogue: &ebook_engine::locator::pages::Catalogue,
        paged: bool,
        origin: &Origin,
    ) -> Value {
        #[cfg(feature = "perf_metrics")]
        let started = std::time::Instant::now();
        if key != self.key || !self.complete {
            return json!({"error":true});
        }
        let Some(session) = &self.session else {
            return json!({"error":true});
        };
        if paged && !catalogue.complete() {
            return json!({"pending":true});
        }
        let Some(origin_address) = projection::origin(index, origin) else {
            return json!({"error":true});
        };
        let order = |address: Address, occurrence| -> Option<Vec<usize>> {
            if paged {
                let (page, slot) = catalogue.destination(address, occurrence)?;
                Some(vec![
                    page,
                    usize::from(address.scope != ebook_engine::source::Scope::Body),
                    slot,
                    index.text_offset(address)?,
                ])
            } else {
                Some(vec![
                    index.block_index(address.scope, address.block)?,
                    index.text_offset(address)?,
                ])
            }
        };
        let Some(origin_key) = order(origin_address, origin.occurrence) else {
            return json!({"error":true});
        };
        let mut hits = Vec::with_capacity(session.hits().len());
        #[cfg(feature = "perf_metrics")]
        let mut note_count = 0;
        #[cfg(feature = "perf_metrics")]
        let mut first_note_page = None;
        for (id, hit) in session.hits().iter().enumerate() {
            if let Some(key) = order(hit.range.start, None) {
                #[cfg(feature = "perf_metrics")]
                if hit.range.start.scope != ebook_engine::source::Scope::Body {
                    note_count += 1;
                    if paged && first_note_page.is_none() {
                        first_note_page = key.first().copied();
                    }
                }
                hits.push(json!({"id":id,"key":key,"point":projection::first(index, hit)}));
            }
        }
        let blocks: Vec<usize> = if paged {
            Vec::new()
        } else {
            index.blocks.iter().map(|block| block.element).collect()
        };
        #[cfg(feature = "perf_metrics")]
        crate::perf_metrics::record(crate::perf_metrics::Event::SearchPlaced {
            matches: hits.len(),
            notes: note_count,
            first_note_page,
            origin_page: paged.then(|| origin_key[0]),
            origin_occurrence: origin.occurrence,
            duration_us: started.elapsed().as_micros(),
        });
        json!({"hits":hits,"blocks":blocks,"origin":{"id":"origin","key":origin_key,"point":projection::address_dom(index, origin_address)}})
    }

    pub(super) fn paint(
        &self,
        key: &str,
        index: &SourceIndex,
        columns: &[Column],
        visible: &[usize],
    ) -> Value {
        if key != self.key || !self.complete {
            return json!({"error":true});
        }
        let Some(session) = &self.session else {
            return json!({"error":true});
        };
        projection::paint(index, session.hits(), columns, visible)
    }
}
