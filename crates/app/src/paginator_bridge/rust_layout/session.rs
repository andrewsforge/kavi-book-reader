//! UI-side ownership of one streaming calculation and its measurement channel.
//!
//! The session captures the page host's geometry and the position to present,
//! looks up the completed result, admits direct restoration or ordinary calculation, and serves its
//! measurement and publication events. After verified EOF it stays open for
//! presentation requests until a newer request, source or geometry supersedes it.

#![expect(
    clippy::future_not_send,
    reason = "The retained Dioxus Eval is bound to the UI executor"
)]

mod channel;
mod restore;

use super::computation::{self, Event, Start};
use super::request::{Geometry, LayoutQueue, Request};
use super::{supersession, trace_failure, Outcome};
use crate::book_loader::LoadedBook;
use crate::settings::Settings;
use crate::{fonts, pagination_cache};
use dioxus::prelude::*;
use tokio::sync::{mpsc, watch};

/// The captured cache key of one request and its accepted completed-result
/// write, which the serial owner awaits when the session ends first.
#[derive(Default)]
pub(super) struct CacheSlot {
    key: Option<String>,
    residual_key: Option<String>,
    pub write: Option<pagination_cache::Write>,
}

/// Accept the captured geometry of this request's owner: finite, positive and
/// bound to the same request/source token as every later exchange.
fn geometry(request: &Request, value: &serde_json::Value) -> Result<Geometry, Outcome> {
    if value.get("stale").and_then(serde_json::Value::as_bool) == Some(true)
        || value.get("superseded").and_then(serde_json::Value::as_bool) == Some(true)
    {
        return Err(Outcome::Superseded);
    }
    if let Some(error) = value.get("error") {
        trace_failure(
            request.generation,
            "Rust layout geometry capture failed",
            &error.to_string(),
        );
        return Err(Outcome::Failed);
    }
    let geometry: Geometry = serde_json::from_value(
        value.get("geometry").cloned().unwrap_or_default(),
    )
    .map_err(|error| {
        trace_failure(
            request.generation,
            "Invalid geometry reply",
            &error.to_string(),
        );
        Outcome::Failed
    })?;
    let owned = geometry
        .token
        .get("request")
        .and_then(serde_json::Value::as_str)
        == Some(request.generation.to_string().as_str())
        && geometry
            .token
            .get("source")
            .and_then(serde_json::Value::as_str)
            == Some(request.source_id.to_string().as_str());
    if !owned {
        return Err(Outcome::Superseded);
    }
    if ![geometry.col_w, geometry.col_h, geometry.root_size]
        .iter()
        .all(|value| value.is_finite() && *value > 0.0)
        || geometry
            .opening
            .as_ref()
            .is_some_and(|saved| saved.page == 0)
    {
        trace_failure(
            request.generation,
            "Invalid geometry capture",
            "Non-finite column geometry or saved page",
        );
        return Err(Outcome::Failed);
    }
    Ok(geometry)
}

/// Own one layout request until it is superseded, cancelled or failed.
/// An accepted completed result leaves its write in `slot` when the session
/// ends before the write does.
pub(super) async fn run(
    request: &Request,
    cfg: ReadSignal<Settings>,
    loaded: Signal<LoadedBook>,
    queue: Signal<LayoutQueue>,
    layout_sig: Signal<Option<String>>,
    slot: &mut CacheSlot,
) -> Outcome {
    let fence = queue.peek().sender.subscribe();
    let start = SessionStart {
        restart: false,
        cancelled: fence.clone(),
    };
    let outcome = run_once(request, cfg, loaded, queue, layout_sig, slot, start).await;
    if matches!(outcome, Outcome::SnapshotRejected) && request.is_current(cfg, loaded, queue) {
        // Observe an invalidation that arrived while the rejected worker joined.
        if fence.has_changed().unwrap_or(true) {
            return supersession(request, cfg, loaded, queue);
        }
        let retry = SessionStart {
            restart: true,
            cancelled: fence,
        };
        run_once(request, cfg, loaded, queue, layout_sig, slot, retry).await
    } else {
        outcome
    }
}

struct SessionStart {
    restart: bool,
    cancelled: watch::Receiver<Option<Request>>,
}

#[allow(
    clippy::too_many_lines,
    reason = "One serial geometry/lookup/calculation and presentation owner"
)]
async fn run_once(
    request: &Request,
    cfg: ReadSignal<Settings>,
    loaded: Signal<LoadedBook>,
    queue: Signal<LayoutQueue>,
    mut layout_sig: Signal<Option<String>>,
    slot: &mut CacheSlot,
    SessionStart {
        restart,
        mut cancelled,
    }: SessionStart,
) -> Outcome {
    if cancelled.has_changed().unwrap_or(true) {
        return supersession(request, cfg, loaded, queue);
    }
    let settings = &request.settings;
    let families = [
        fonts::stack(&settings.font_body),
        fonts::stack(&settings.font_heading),
        fonts::stack(&settings.font_note),
        fonts::stack(&settings.font_verse),
    ];
    #[cfg(all(debug_assertions, feature = "trace_logs"))]
    tracing::trace!(
        generation = request.generation,
        size = settings.size_body,
        "Rust layout started"
    );
    #[cfg(feature = "perf_metrics")]
    crate::perf_metrics::record(crate::perf_metrics::Event::LayoutStarted {
        generation: request.generation,
    });
    if layout_sig.peek().is_some() {
        layout_sig.set(None);
    }
    let (wants, wanted) = watch::channel(None);
    // A relayout can reuse the request generation, never its previous ranges.
    *request.catalogue.write().await = ebook_engine::locator::pages::Catalogue::default();
    let mut channel = channel::Channel::new(
        document::eval(&request.operation_script(restart)),
        request,
        wants,
    );
    let opened = pagination_cache::open();
    let mut watcher = cancelled.clone();
    let (opened, captured) = tokio::join!(opened, channel.receive(&mut watcher));
    if !request.is_current(cfg, loaded, queue) {
        return Outcome::Cancelled;
    }
    let geometry = match captured.and_then(|value| geometry(request, &value)) {
        Ok(geometry) => geometry,
        Err(Outcome::Superseded) => return supersession(request, cfg, loaded, queue),
        Err(outcome) => return outcome,
    };
    channel.bind(geometry.token.clone());
    #[cfg(feature = "perf_metrics")]
    crate::perf_metrics::record(crate::perf_metrics::Event::Geometry {
        generation: request.generation,
        width: geometry.col_w,
        height: geometry.col_h,
    });
    // Look up completed results before measuring any book text, image or table.
    let attempt = if restart {
        restore::Attempt::Retry {
            reseed: slot.residual_key.is_some(),
        }
    } else {
        restore::Attempt::Open
    };
    let admitted = restore::admit(
        request,
        &geometry,
        &families,
        matches!(opened, Ok(true)),
        attempt,
        &mut channel,
        &mut cancelled.clone(),
    )
    .await;
    if !request.is_current(cfg, loaded, queue) {
        return Outcome::Cancelled;
    }
    let (frame, admission, residual_key) = match admitted {
        Ok(result) => result,
        Err(Outcome::Superseded) => return supersession(request, cfg, loaded, queue),
        Err(outcome) => return outcome,
    };
    slot.key.clone_from(&frame.key);
    slot.residual_key = residual_key;
    #[cfg(feature = "perf_metrics")]
    {
        let (outcome, pages) = match &admission {
            _ if restart => ("retry", 0),
            computation::Admission::Direct(snapshot) => ("candidate", snapshot.pages.len()),
            computation::Admission::VerifyResidual { snapshot, .. } => {
                ("residual_candidate", snapshot.pages.len())
            }
            computation::Admission::Ordinary(pagination_cache::Lookup::Unavailable) => {
                ("unavailable", 0)
            }
            computation::Admission::Ordinary(pagination_cache::Lookup::Corrupt) => ("invalid", 0),
            computation::Admission::Ordinary(pagination_cache::Lookup::Missing) => ("miss", 0),
            computation::Admission::Ordinary(pagination_cache::Lookup::Hit(_)) => ("untrusted", 0),
        };
        crate::perf_metrics::record(crate::perf_metrics::Event::LayoutSnapshot {
            generation: request.generation,
            outcome,
            pages,
        });
    }
    let start = match (geometry.opening, geometry.target) {
        (Some(saved), _) => Start::Opening(saved),
        (None, Some(address)) => Start::Address(address),
        (None, None) => Start::Page(0),
    };
    // A channel failure can preempt the worker's own rejection message. An
    // admitted snapshot gets at most one ordinary retry; supersession never retries it.
    let snapshot = !matches!(admission, computation::Admission::Ordinary(_));
    let mut verification = matches!(admission, computation::Admission::VerifyResidual { .. })
        .then(|| tokio::time::Instant::now() + std::time::Duration::from_secs(5));
    #[cfg(feature = "perf_metrics")]
    let mut timed_out = false;
    let (events, mut receiver) = mpsc::channel(1);
    let input = request.clone();
    let mut worker = Some(tokio::spawn(async move {
        computation::compute(input, families, frame, start, admission, events, wanted).await
    }));
    let size = [geometry.col_w, geometry.col_h];
    let outcome = loop {
        let mut watcher = cancelled.clone();
        tokio::select! {
            biased;
            _ = cancelled.changed() => break supersession(request, cfg, loaded, queue),
            () = async {
                if let Some(deadline) = verification {
                    tokio::time::sleep_until(deadline).await;
                }
            }, if verification.is_some() => {
                #[cfg(feature = "perf_metrics")]
                { timed_out = true; }
                break Outcome::Failed;
            },
            written = async {
                match slot.write.as_mut() {
                    Some(write) => write.await,
                    None => std::future::pending().await,
                }
            }, if slot.write.is_some() => {
                slot.write = None;
                match written {
                    Ok(Ok(bytes)) => {
                        #[cfg(all(debug_assertions, feature = "trace_logs"))]
                        tracing::trace!(generation = request.generation, bytes, "Pagination cache write completed");
                        #[cfg(not(all(debug_assertions, feature = "trace_logs")))]
                        let _ = bytes;
                    }
                    Ok(Err(error)) => trace_failure(request.generation, "Pagination cache write failed", &error),
                    Err(error) => trace_failure(request.generation, "Pagination cache writer failed", &error.to_string()),
                }
            },
            event = receiver.recv() => {
                let Some(event) = event else {
                    let Some(handle) = worker.take() else {
                        break Outcome::Failed;
                    };
                    let error = match handle.await {
                        Ok(Err(error)) => error,
                        Ok(Ok(())) => "Layout calculation ended".to_owned(),
                        Err(error) => error.to_string(),
                    };
                    trace_failure(request.generation, "Rust layout computation failed", &error);
                    break if request.is_current(cfg, loaded, queue) { Outcome::Failed } else { Outcome::Cancelled };
                };
                if !request.is_current(cfg, loaded, queue) {
                    break Outcome::Cancelled;
                }
                let confirmed = matches!(event, Event::ConfirmFaces(_));
                let delivery = handle(request, &mut channel, event, size, &mut watcher, slot, layout_sig);
                let handled = if let Some(deadline) = verification {
                    tokio::time::timeout_at(deadline, delivery).await.unwrap_or_else(|_| {
                        #[cfg(feature = "perf_metrics")]
                        { timed_out = true; }
                        Err(Outcome::Failed)
                    })
                } else {
                    delivery.await
                };
                if let Err(outcome) = handled {
                    break match outcome {
                        Outcome::Superseded => supersession(request, cfg, loaded, queue),
                        outcome => outcome,
                    };
                }
                if confirmed {
                    verification = None;
                }
            },
            message = channel.receive(&mut watcher) => match message {
                Ok(value) => {
                    if let Some(error) = value.get("error") {
                        trace_failure(request.generation, "Page owner failed", &error.to_string());
                        break Outcome::Failed;
                    }
                    if value.get("stale").and_then(serde_json::Value::as_bool) == Some(true) {
                        break supersession(request, cfg, loaded, queue);
                    }
                }
                Err(Outcome::Superseded) => break supersession(request, cfg, loaded, queue),
                Err(outcome) => break outcome,
            },
        }
    };
    receiver.close();
    if let Some(handle) = worker {
        handle.abort();
        if let Err(error) = handle.await {
            if !error.is_cancelled() {
                trace_failure(
                    request.generation,
                    "Layout calculation task failed",
                    &error.to_string(),
                );
            }
        }
    }
    if snapshot && matches!(outcome, Outcome::Failed) {
        #[cfg(feature = "perf_metrics")]
        crate::perf_metrics::record(crate::perf_metrics::Event::LayoutSnapshot {
            generation: request.generation,
            outcome: if timed_out {
                "residual_timeout"
            } else {
                "invalid"
            },
            pages: 0,
        });
        Outcome::SnapshotRejected
    } else {
        outcome
    }
}

async fn publish(
    request: &Request,
    channel: &mut channel::Channel,
    packet: serde_json::Value,
    present: bool,
    cancelled: &mut watch::Receiver<Option<Request>>,
) -> Result<(), Outcome> {
    #[cfg(feature = "perf_metrics")]
    let (pages, complete) = (
        packet["catalogue"]["offset"].as_u64().unwrap_or(0)
            + packet["catalogue"]["pages"]
                .as_array()
                .map_or(0, |pages| pages.len() as u64),
        packet["catalogue"]["done"].as_bool() == Some(true),
    );
    #[cfg(all(debug_assertions, feature = "trace_logs"))]
    let started = std::time::Instant::now();
    let restored = packet.get("snapshot").and_then(serde_json::Value::as_bool) == Some(true);
    let accepted = match channel.pages(packet, cancelled).await {
        Ok(false) | Err(Outcome::Failed) if restored => {
            #[cfg(feature = "perf_metrics")]
            crate::perf_metrics::record(crate::perf_metrics::Event::LayoutSnapshot {
                generation: request.generation,
                outcome: "invalid",
                pages: 0,
            });
            return Err(Outcome::SnapshotRejected);
        }
        other => other?,
    };
    if !accepted {
        trace_failure(
            request.generation,
            "Publication failed",
            "Page owner rejected the packet",
        );
        return Err(Outcome::Failed);
    }
    #[cfg(all(debug_assertions, feature = "trace_logs"))]
    tracing::trace!(
        generation = request.generation,
        present,
        roundtrip_ms = started.elapsed().as_secs_f64() * 1000.0,
        "Rust pages applied"
    );
    #[cfg(feature = "perf_metrics")]
    crate::perf_metrics::record(crate::perf_metrics::Event::Publication {
        generation: request.generation,
        pages: usize::try_from(pages).unwrap_or(usize::MAX),
        complete,
        ready: present,
    });
    #[cfg(not(any(
        feature = "perf_metrics",
        all(debug_assertions, feature = "trace_logs")
    )))]
    let _ = present;
    Ok(())
}

/// Serve one calculation event on the retained channel.
#[allow(
    clippy::too_many_arguments,
    reason = "one event served with the session's channel, geometry and cache slot"
)]
async fn handle(
    request: &Request,
    channel: &mut channel::Channel,
    event: Event,
    size: [f32; 2],
    cancelled: &mut watch::Receiver<Option<Request>>,
    slot: &mut CacheSlot,
    mut layout_sig: Signal<Option<String>>,
) -> Result<(), Outcome> {
    let delivered = match event {
        Event::Hosts { hosts, reply } => {
            #[cfg(all(debug_assertions, feature = "trace_logs"))]
            let (started, count) = (std::time::Instant::now(), hosts.len());
            let hosted = channel.hosts(request, hosts, size, cancelled).await?;
            #[cfg(all(debug_assertions, feature = "trace_logs"))]
            tracing::trace!(
                generation = request.generation,
                hosts = count,
                images = hosted.images.len(),
                tables = hosted.tables.len(),
                roundtrip_ms = started.elapsed().as_secs_f64() * 1000.0,
                "Host measurement exchange"
            );
            reply.send(Ok(hosted)).is_ok()
        }
        Event::Measure {
            struts,
            batch,
            capture,
            reply,
        } => {
            #[cfg(all(debug_assertions, feature = "trace_logs"))]
            let (started, units) = (
                std::time::Instant::now(),
                batch
                    .as_ref()
                    .and_then(|batch| batch["inputs"].as_array())
                    .map_or(0, Vec::len),
            );
            let primitives = channel.measure(&struts, batch, capture, cancelled).await?;
            #[cfg(all(debug_assertions, feature = "trace_logs"))]
            tracing::trace!(
                generation = request.generation,
                units,
                struts = struts.len(),
                roundtrip_ms = started.elapsed().as_secs_f64() * 1000.0,
                "Primitive measurement exchange"
            );
            reply.send(Ok(primitives)).is_ok()
        }
        Event::Pages {
            packet,
            present,
            reply,
        } => {
            publish(request, channel, packet, present, cancelled).await?;
            reply.send(Ok(true)).is_ok()
        }
        Event::ConfirmFaces(reply) => {
            let bound = channel.residual_faces(None, cancelled).await?;
            reply.send(bound).is_ok()
        }
        Event::RejectSnapshot => {
            #[cfg(feature = "perf_metrics")]
            crate::perf_metrics::record(crate::perf_metrics::Event::LayoutSnapshot {
                generation: request.generation,
                outcome: "invalid",
                pages: 0,
            });
            return Err(Outcome::SnapshotRejected);
        }
        Event::Finished {
            record,
            signature,
            write,
        } => {
            // The accepted result keeps its captured key; the write never gates
            // presentation and is awaited by this session or the serial owner.
            let key = if record.residual.is_some() {
                &slot.residual_key
            } else {
                &slot.key
            };
            if let (true, Some(key)) = (write, key.clone()) {
                let write = pagination_cache::store(
                    key,
                    *record,
                    #[cfg(feature = "perf_metrics")]
                    request.generation,
                );
                slot.write = Some(write);
            }
            layout_sig.set(signature);
            #[cfg(feature = "perf_metrics")]
            crate::perf_metrics::record(crate::perf_metrics::Event::LayoutOutcome {
                generation: request.generation,
                outcome: "published",
            });
            true
        }
    };
    if !delivered {
        trace_failure(
            request.generation,
            "Calculation reply dropped",
            "The calculation ended",
        );
    }
    Ok(())
}
