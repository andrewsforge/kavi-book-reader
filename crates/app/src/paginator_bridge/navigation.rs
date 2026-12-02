//! Source-bound read-only lookup for internal links and the transitional matcher.
//! This channel never presents pages; the existing native owner does that once.

mod search;

use super::rust_layout::LayoutQueue;
use crate::book_loader::{BookContent, LoadedBook};
use crate::settings::Settings;
use dioxus::prelude::*;
use ebook_engine::locator::contents;
use ebook_engine::source::{Address, Scope};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;

#[derive(Deserialize)]
struct Query {
    id: u32,
    #[serde(default)]
    generation: Option<String>,
    #[serde(flatten)]
    operation: Operation,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Operation {
    Target {
        href: String,
    },
    Pages {
        points: Vec<[u32; 2]>,
    },
    Search {
        session: String,
        query: String,
        whole: bool,
    },
    CancelSearch {
        session: String,
    },
    PlaceSearch {
        session: String,
        origin: search::Origin,
    },
    PaintSearch {
        session: String,
        columns: Vec<search::Column>,
        visible: Vec<usize>,
    },
}

/// Serve native source decisions without another presentation or search owner.
/// The source and layout generation are rechecked after every asynchronous wait.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) fn use_lookup(
    loaded: Signal<LoadedBook>,
    cfg: ReadSignal<Settings>,
    queue: Signal<LayoutQueue>,
) {
    use_resource(move || async move {
        let book = loaded();
        let Some(BookContent::Reflow(reflow)) = book.content.as_ref() else {
            document::eval("window.__kaviLookupStop && window.__kaviLookupStop();");
            return;
        };
        let source = reflow.source_id;
        let control = search::Control::new(source);
        let mut search = search::State::default();
        let mut eval = document::eval(&script(source));
        while let Ok(value) = eval.recv::<Value>().await {
            if value.is_null() {
                break;
            }
            let identity = value.get("id").and_then(Value::as_u64);
            let query = match serde_json::from_value::<Query>(value) {
                Ok(query) => query,
                Err(error) => {
                    super::rust_layout::trace_failure(
                        source,
                        "Invalid navigation lookup",
                        &error.to_string(),
                    );
                    let reply = identity.map_or_else(
                        || json!({"reset":true}),
                        |id| json!({"id":id,"result":{"error":true}}),
                    );
                    if let Err(error) = eval.send(reply) {
                        super::rust_layout::trace_failure(
                            source,
                            "Invalid lookup reply failed",
                            &error.to_string(),
                        );
                        break;
                    }
                    continue;
                }
            };
            let current_source = match loaded.peek().content.as_ref() {
                Some(BookContent::Reflow(current)) => Some(current.source_id),
                _ => None,
            };
            if current_source != Some(source) {
                break;
            }
            let generation = queue.peek().generation;
            let catalogue = Arc::clone(&queue.peek().catalogue);
            let valid = query
                .generation
                .as_ref()
                .is_none_or(|id| *id == generation.to_string());
            // Never retain a Dioxus signal read guard while resolving a target.
            let paged = cfg.peek().paged;
            let result = if valid {
                // Resolving an unopened target may atomize a whole source block.
                // The worker shares the immutable payload instead of copying it.
                match answer(
                    query.operation,
                    Arc::clone(reflow),
                    catalogue,
                    paged,
                    &mut search,
                    Arc::clone(&control.current),
                )
                .await
                {
                    Ok(result) => result,
                    Err(error) => {
                        super::rust_layout::trace_failure(
                            source,
                            "Native target resolution failed",
                            &error.to_string(),
                        );
                        json!({"error":true})
                    }
                }
            } else {
                Value::Null
            };
            let live = matches!(loaded.peek().content.as_ref(), Some(BookContent::Reflow(current)) if current.source_id == source)
                && query
                    .generation
                    .as_ref()
                    .is_none_or(|id| *id == queue.peek().generation.to_string());
            if let Err(error) =
                eval.send(json!({"id":query.id,"result":if live {result} else {Value::Null}}))
            {
                super::rust_layout::trace_failure(
                    source,
                    "Navigation lookup reply failed",
                    &error.to_string(),
                );
                break;
            }
        }
        // Close this query before its Eval is released; failed transport must
        // disable the browser entry point rather than leave pending promises.
        if let Err(error) = eval.send(json!({"stop":true})) {
            super::rust_layout::trace_failure(source, "Lookup close failed", &error.to_string());
            document::eval(&format!("if(window.kaviSourceLookup && window.kaviSourceLookup.source==='{source}')window.__kaviLookupStop();"));
        }
    });
}

async fn answer(
    operation: Operation,
    reflow: Arc<crate::book_loader::ReflowBook>,
    catalogue: Arc<tokio::sync::RwLock<ebook_engine::locator::pages::Catalogue>>,
    paged: bool,
    search: &mut search::State,
    current: Arc<std::sync::atomic::AtomicU64>,
) -> Result<Value, tokio::task::JoinError> {
    match operation {
        Operation::Search {
            session,
            query,
            whole,
        } if query.len() <= 4096 => search.scan(session, &query, whole, reflow, current).await,
        Operation::CancelSearch { session } => {
            search.cancel(&session);
            Ok(Value::Null)
        }
        Operation::PlaceSearch { session, origin } => {
            let state = std::mem::take(search);
            let (state, value) = tokio::task::spawn_blocking(move || {
                let catalogue = catalogue.blocking_read();
                let value = state.place(&session, &reflow.source.index, &catalogue, paged, &origin);
                drop(catalogue);
                (state, value)
            })
            .await?;
            *search = state;
            Ok(value)
        }
        Operation::PaintSearch {
            session,
            columns,
            visible,
        } if columns.len() <= 2
            && visible.len() <= 4096
            && columns.iter().all(|column| column.map.len() <= 100_000) =>
        {
            let state = std::mem::take(search);
            let (state, value) = tokio::task::spawn_blocking(move || {
                let value = state.paint(&session, &reflow.source.index, &columns, &visible);
                (state, value)
            })
            .await?;
            *search = state;
            Ok(value)
        }
        Operation::PaintSearch { .. } | Operation::Search { .. } => Ok(json!({"error":true})),
        Operation::Target { href } => {
            let target =
                tokio::task::spawn_blocking(move || contents::target(&reflow.source.index, &href))
                    .await?;
            let Some(target) = target else {
                return Ok(Value::Null);
            };
            Ok(json!({"node":target.node}))
        }
        Operation::Pages { points } if points.len() <= 128 => {
            let catalogue = catalogue.read().await;
            if !paged || !catalogue.complete() {
                return Ok(json!({"pending":true}));
            }
            let numbers: Vec<Option<usize>> = points
                .iter()
                .map(|[block, atom]| {
                    catalogue.page(Address {
                        scope: Scope::Body,
                        block: *block,
                        atom: *atom,
                        byte: 0,
                    })
                })
                .collect();
            drop(catalogue);
            Ok(json!({"pages":numbers}))
        }
        Operation::Pages { .. } => {
            #[cfg(all(debug_assertions, feature = "trace_logs"))]
            tracing::trace!("Native page lookup exceeds the bounded batch");
            Ok(json!({"error":true}))
        }
    }
}

fn script(source: u64) -> String {
    format!(
        r"if(window.__kaviLookupStop)window.__kaviLookupStop();
var channel=dioxus, pending=new Map(), seq=0, stopped=false, source='{source}', finish;
var ending=new Promise(function(resolve){{finish=resolve;}});
var mine=window.kaviSourceLookup=function(query){{
  if(stopped || window.kaviSourceLookup!==mine)return Promise.resolve(null);
  var paged=!!document.querySelector('.reader.paged'), n=window.__kaviPag && window.__kaviPag.native;
  var sourceOnly=query.kind==='search'||query.kind==='cancel_search';
  var generation=!sourceOnly && paged && n ? n.token.request : null;
  var id=++seq;
  return new Promise(function(resolve){{
    pending.set(id,{{resolve:resolve,generation:generation,token:paged && n ? n.token : null}});
    try{{channel.send(Object.assign({{}},query,{{id:id,generation:generation}}));}}
    catch(error){{pending.delete(id);resolve(null);if(window.kaviSourceLookup===mine)window.__kaviLookupStop();}}
  }});
}};
mine.source=source;mine.revision=0;
window.dispatchEvent(new Event('kavi:lookup'));
window.__kaviLookupStop=function(){{
  stopped=true;pending.forEach(function(waiter){{waiter.resolve(null);}});pending.clear();
  finish({{stop:true}});
  channel.send(null);if(window.kaviSourceLookup===mine)window.kaviSourceLookup=null;
  window.dispatchEvent(new Event('kavi:lookup'));
}};
while(!stopped){{
  var reply=await Promise.race([channel.recv(),ending]);
  if(reply.stop){{if(window.kaviSourceLookup===mine)window.__kaviLookupStop();break;}}
  if(reply.reset){{
    pending.forEach(function(waiter){{waiter.resolve(null);}});pending.clear();mine.revision++;
    window.dispatchEvent(new Event('kavi:lookup'));continue;
  }}
  var waiter=pending.get(reply.id);
  if(!waiter)continue;pending.delete(reply.id);
  var root=document.querySelector('.reader.scroll .viewport .page'), pages=document.querySelector('.reader.paged #kavi-pages[data-kavi-source]'), n=window.__kaviPag && window.__kaviPag.native;
  var live=window.kaviSourceLookup===mine && (waiter.generation===null ?
    ((root && root.firstChild && root.firstChild.nodeValue==='kavi-source:'+source) || (pages && pages.getAttribute('data-kavi-source')===source)) :
    n && n.token===waiter.token && n.token.source===source && n.token.request===waiter.generation);
  waiter.resolve(live ? reply.result : null);
}}
"
    )
}
