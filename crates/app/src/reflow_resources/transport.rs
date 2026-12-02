//! Bounded image metadata exchanges for existing layout owners.

use dioxus::prelude::*;

/// Every exchange belongs to one captured source and measurement operation.
#[derive(serde::Deserialize)]
pub struct Packet {
    pub source: String,
    pub revision: String,
    pub sequence: String,
    pub input: CheckedInput,
}

/// Keep a malformed operation inside its envelope so the next request can proceed.
#[derive(serde::Deserialize)]
#[serde(untagged)]
pub enum CheckedInput {
    Valid(Input),
    Invalid(serde::de::IgnoredAny),
}

/// A bounded resource operation requested by a browser measurement phase.
#[derive(serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Input {
    ScrollHosts {
        cursor: usize,
    },
    Headers {
        ids: Vec<usize>,
    },
    Fit {
        request: ebook_engine::linebreak::image_fit::Request,
    },
    Table {
        request: super::tables::Request,
    },
}

#[derive(serde::Serialize)]
pub struct Reply {
    source: String,
    revision: String,
    sequence: String,
    #[serde(flatten)]
    output: Output,
}

#[derive(serde::Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Output {
    ScrollHosts {
        result: crate::paginator_bridge::ScrollImageHosts,
    },
    Headers {
        dimensions: Vec<Option<[u32; 2]>>,
    },
    Fit {
        result: ebook_engine::linebreak::image_fit::Response,
    },
    Table {
        result: super::tables::Reply,
    },
    Error {
        error: String,
    },
}

/// Inspect only the requested headers, retaining source bytes until the worker joins.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub async fn answer(
    packet: Packet,
    tables: &mut super::tables::Session,
    cancelled: impl Fn() -> bool + Send + 'static,
) -> Reply {
    #[cfg(all(debug_assertions, feature = "trace_logs"))]
    let started = std::time::Instant::now();
    let output = if matches!(
        &packet.input,
        CheckedInput::Valid(Input::Table {
            request: super::tables::Request::Cancel
        })
    ) {
        tables.cancel(&packet.source, &packet.revision);
        Output::Table {
            result: super::tables::Reply::Complete { tables: Vec::new() },
        }
    } else {
        match packet.source.parse::<u64>().ok().and_then(super::capture) {
            Some(source) if source.source.to_string() == packet.source => match packet.input {
                CheckedInput::Invalid(_) => Output::Error {
                    error: "Invalid image measurement input".into(),
                },
                CheckedInput::Valid(Input::Fit { request }) => {
                    match ebook_engine::linebreak::image_fit::fit(&request) {
                        Ok(result) => Output::Fit { result },
                        Err(error) => Output::Error {
                            error: error.to_string(),
                        },
                    }
                }
                CheckedInput::Valid(Input::ScrollHosts { cursor }) => {
                    if let Some(book) = super::capture_book(source.source) {
                        match tokio::task::spawn_blocking(move || {
                            crate::paginator_bridge::scroll_image_hosts(&book, cursor)
                        })
                        .await
                        {
                            Ok(Ok(result)) => Output::ScrollHosts { result },
                            Ok(Err(error)) => Output::Error {
                                error: error.into(),
                            },
                            Err(error) => Output::Error {
                                error: format!("Scroll context worker failed: {error}"),
                            },
                        }
                    } else {
                        Output::Error {
                            error: "Scroll source was replaced".into(),
                        }
                    }
                }
                CheckedInput::Valid(Input::Table { request }) => {
                    answer_table(
                        source.source,
                        packet.revision.clone(),
                        request,
                        tables,
                        cancelled,
                    )
                    .await
                }
                CheckedInput::Valid(Input::Headers { ids }) if ids.len() <= 128 => {
                    match tokio::task::spawn_blocking(move || {
                        let mut dimensions = Vec::with_capacity(ids.len());
                        for id in ids {
                            dimensions.push(source.dimensions(id)?);
                        }
                        Ok::<_, super::Error>(dimensions)
                    })
                    .await
                    {
                        Ok(Ok(dimensions)) => Output::Headers { dimensions },
                        Ok(Err(error)) => Output::Error {
                            error: error.to_string(),
                        },
                        Err(_) => Output::Error {
                            error: "Image header worker failed".into(),
                        },
                    }
                }
                CheckedInput::Valid(Input::Headers { .. }) => Output::Error {
                    error: "Image header batch exceeds 128 resources".into(),
                },
            },
            _ => Output::Error {
                error: "Image source was replaced".into(),
            },
        }
    };
    #[cfg(all(debug_assertions, feature = "trace_logs"))]
    tracing::trace!(source = %packet.source, revision = %packet.revision, sequence = %packet.sequence, elapsed_us = started.elapsed().as_micros(), failed = matches!(output, Output::Error { .. }), "Image batch reply");
    Reply {
        source: packet.source,
        revision: packet.revision,
        sequence: packet.sequence,
        output,
    }
}

async fn answer_table(
    source: u64,
    revision: String,
    request: super::tables::Request,
    tables: &mut super::tables::Session,
    cancelled: impl Fn() -> bool + Send + 'static,
) -> Output {
    if let Some(book) = super::capture_book(source) {
        let mut session = std::mem::take(tables);
        match tokio::task::spawn_blocking(move || {
            let source = book.source_id.to_string();
            let result = session.answer(book, &revision, request, cancelled);
            if matches!(&result, Ok(super::tables::Reply::Complete { .. })) {
                session.cancel(&source, &revision);
            }
            (session, result)
        })
        .await
        {
            Ok((session, result)) => {
                *tables = session;
                match result {
                    Ok(result) => Output::Table { result },
                    Err(error) => Output::Error {
                        error: error.to_string(),
                    },
                }
            }
            Err(error) => Output::Error {
                error: format!("Table worker failed: {error}"),
            },
        }
    } else {
        Output::Error {
            error: "Table source was replaced".into(),
        }
    }
}

const CHANNEL: &str = r"
var channel=dioxus, pending=null, inflight=null;
if(window.__kaviImageChannelStop)window.__kaviImageChannelStop();
function finish(error,value){
  var p=pending;if(!p)return;pending=null;
  p.observer.disconnect();p.events.forEach(function(name){window.removeEventListener(name,p.check)});
  document.removeEventListener('visibilitychange',p.check);
  if(error)p.reject(error);else p.resolve(value);
}
function sendPending(){
  if(inflight||!pending)return;
  inflight=pending.packet;
  try{channel.send(inflight)}catch(error){inflight=null;finish(error)}
}
window.__kaviImageChannelStop=function(){finish(new Error('Image channel closed'));};
window.kaviCancelTables=function(packet){
  channel.send({source:packet.source,revision:packet.revision,sequence:packet.sequence,input:{kind:'table',request:{phase:'cancel'}}});
};
window.kaviImageExchange=function(packet,current){
  if(pending)finish(new Error('Image operation superseded'));
  return new Promise(function(resolve,reject){
    var p={packet:packet,resolve:resolve,reject:reject,current:current,
      events:['kavi:layout','kavi:rust-request','kavi:web-context','resize']};
    p.check=function(){if(pending===p&&!current())finish(new Error('Image operation superseded'))};
    p.observer=new MutationObserver(p.check);pending=p;
    p.observer.observe(document.documentElement,{childList:true,subtree:true,attributes:true});
    p.events.forEach(function(name){window.addEventListener(name,p.check)});
    document.addEventListener('visibilitychange',p.check);p.check();
    if(pending!==p)return;
    sendPending();
  });
};
try{
  while(true){
    var value=await channel.recv(),p=pending;
    if(inflight&&value.source===inflight.source&&value.revision===inflight.revision&&value.sequence===inflight.sequence)inflight=null;
    if(p&&value.source===p.packet.source&&value.revision===p.packet.revision&&value.sequence===p.packet.sequence){
      if(!p.current())finish(new Error('Image operation superseded'));
      else if(value.kind==='error')finish(new Error(value.error));
      else finish(null,value);
    }
    sendPending();
  }
}finally{finish(new Error('Image channel closed'));}
";

struct CompatibilityOwner(std::sync::Arc<std::sync::atomic::AtomicBool>);

impl Drop for CompatibilityOwner {
    fn drop(&mut self) {
        self.0.store(true, std::sync::atomic::Ordering::Release);
    }
}

/// Install the bounded compatibility channel and interrupt same-source obsolete work.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn install() {
    use_future(|| async {
        let mut eval = document::eval(CHANNEL);
        let mut tables = super::tables::Session::default();
        let mut queued: Option<Packet> = None;
        loop {
            let packet = if let Some(packet) = queued.take() {
                packet
            } else {
                match eval.recv::<Packet>().await {
                    Ok(packet) => packet,
                    Err(_) => break,
                }
            };
            let source = packet.source.parse::<u64>().ok();
            let identity = (packet.source.clone(), packet.revision.clone());
            let owner = CompatibilityOwner(std::sync::Arc::new(
                std::sync::atomic::AtomicBool::new(false),
            ));
            let interrupted = std::sync::Arc::clone(&owner.0);
            let reply = {
                let work = answer(packet, &mut tables, move || {
                    interrupted.load(std::sync::atomic::Ordering::Acquire)
                        || source.and_then(super::capture).is_none()
                });
                tokio::pin!(work);
                loop {
                    tokio::select! {
                        biased;
                        incoming=eval.recv::<Packet>(), if queued.is_none()=>{
                            if let Ok(packet)=incoming {
                                    let cancel=matches!(&packet.input,CheckedInput::Valid(Input::Table { request:super::tables::Request::Cancel }));
                                    let same=packet.source==identity.0 && packet.revision==identity.1;
                                    if (cancel&&same)||(!cancel&&!same) {
                                        owner.0.store(true,std::sync::atomic::Ordering::Release);
                                    }
                                    queued=Some(packet);
                            } else {
                                    owner.0.store(true,std::sync::atomic::Ordering::Release);
                                    drop(work.await);
                                    break None;
                            }
                        }
                        reply=&mut work=>break Some(reply),
                    }
                }
            };
            let Some(reply) = reply else {
                break;
            };
            if let Err(error) = eval.send(reply) {
                #[cfg(all(debug_assertions, feature = "trace_logs"))]
                tracing::warn!(%error,"Image compatibility channel closed");
                #[cfg(not(all(debug_assertions, feature = "trace_logs")))]
                drop(error);
                break;
            }
        }
    });
}
