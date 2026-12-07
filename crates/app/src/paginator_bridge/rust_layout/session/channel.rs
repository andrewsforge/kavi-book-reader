//! The retained measurement channel of one layout request: correlated resource
//! replies, supplied-host and table exchanges, primitive measurement and page
//! publication. Presentation requests of the page owner arriving on the same
//! channel are forwarded to the calculation.

#![expect(
    clippy::future_not_send,
    reason = "The retained Dioxus Eval is bound to the UI executor"
)]

use super::super::computation::{Hosted, Primitives, Row};
use super::super::request::{Request, Want};
use super::super::{trace_failure, Outcome};
use crate::reflow_resources::tables::{Metrics, Reply, Request as TableRequest, Resolved, Session};
use dioxus::prelude::document;
use ebook_engine::html::measurement::Host;
use ebook_engine::metrics::units::UnitContext;
use serde_json::{json, Value};
use std::sync::Arc;
use tokio::sync::watch;

/// Own one measurement channel, its revision and monotonically increasing sequence.
pub(super) struct Channel {
    pub(super) eval: document::Eval,
    generation: u64,
    source: String,
    revision: Option<String>,
    sequence: u64,
    tables: Session,
    pub(super) token: Value,
    wants: watch::Sender<Option<Want>>,
}

impl Drop for Channel {
    fn drop(&mut self) {
        if let Err(error) = self.eval.send(json!({"op":"cancel"})) {
            trace_failure(
                self.generation,
                "Measurement channel close finished",
                &error.to_string(),
            );
        }
        #[cfg(all(debug_assertions, feature = "trace_logs"))]
        tracing::trace!(generation = self.generation, "Measurement channel released");
    }
}

#[derive(serde::Deserialize)]
struct Fit {
    element: usize,
    width: f32,
    height: f32,
}

#[derive(serde::Deserialize)]
struct HostReply {
    images_ready: bool,
    images: Vec<Row>,
    fits: Vec<Fit>,
    tables: Option<TableRequest>,
}

fn failure(generation: u64, step: &str, value: &Value) -> Option<Outcome> {
    if value.get("stale").and_then(Value::as_bool) == Some(true)
        || value.get("superseded").and_then(Value::as_bool) == Some(true)
    {
        return Some(Outcome::Superseded);
    }
    value.get("error").map(|error| {
        trace_failure(generation, step, &error.to_string());
        Outcome::Failed
    })
}

impl Channel {
    /// Bind cleanup to the operation before its first asynchronous wait.
    pub(super) fn new(
        eval: document::Eval,
        request: &Request,
        wants: watch::Sender<Option<Want>>,
    ) -> Self {
        Self {
            eval,
            generation: request.generation,
            source: request.source_id.to_string(),
            revision: None,
            sequence: 0,
            tables: Session::default(),
            token: Value::Null,
            wants,
        }
    }

    /// Bind resource replies to the token of the captured geometry.
    pub(super) fn bind(&mut self, token: Value) {
        self.revision = Some(format!("{}:{}", self.generation, token["epoch"]));
        self.token = token;
    }

    fn send(&self, command: &Value, step: &str) -> Result<(), Outcome> {
        self.eval.send(command.clone()).map_err(|error| {
            trace_failure(self.generation, step, &error.to_string());
            Outcome::Failed
        })
    }

    /// Next reply of the page owner. Presentation requests are forwarded and
    /// resource packets are answered on the way.
    pub(super) async fn receive(
        &mut self,
        cancelled: &mut watch::Receiver<Option<Request>>,
    ) -> Result<Value, Outcome> {
        loop {
            let mut message = tokio::select! {
                biased;
                _ = cancelled.changed() => return Err(Outcome::Superseded),
                message = self.eval.recv::<Value>() => message,
            }
            .map_err(|error| {
                trace_failure(
                    self.generation,
                    "Measurement receive failed",
                    &error.to_string(),
                );
                Outcome::Failed
            })?;
            if let Some(want) = message.get_mut("want").map(Value::take) {
                match serde_json::from_value::<Want>(want) {
                    Ok(want) => {
                        #[cfg(all(debug_assertions, feature = "trace_logs"))]
                        tracing::trace!(
                            generation = self.generation,
                            ?want,
                            "Presentation request received"
                        );
                        self.wants.send_replace(Some(want));
                    }
                    Err(error) => {
                        trace_failure(
                            self.generation,
                            "Invalid presentation request",
                            &error.to_string(),
                        );
                    }
                }
                continue;
            }
            let Some(packet) = message.get_mut("resource").map(Value::take) else {
                return Ok(message);
            };
            let packet: crate::reflow_resources::transport::Packet = serde_json::from_value(packet)
                .map_err(|error| {
                    trace_failure(
                        self.generation,
                        "Invalid resource packet",
                        &error.to_string(),
                    );
                    Outcome::Failed
                })?;
            if packet.source != self.source || self.revision.as_ref() != Some(&packet.revision) {
                return Err(Outcome::Superseded);
            }
            self.sequence = self.sequence.checked_add(1).ok_or(Outcome::Failed)?;
            if packet.sequence != self.sequence.to_string() {
                return Err(Outcome::Failed);
            }
            let owner = cancelled.clone();
            let reply =
                crate::reflow_resources::transport::answer(packet, &mut self.tables, move || {
                    owner.has_changed().unwrap_or(true)
                })
                .await;
            if cancelled.has_changed().unwrap_or(true) {
                return Err(Outcome::Superseded);
            }
            self.eval.send(reply).map_err(|error| {
                trace_failure(self.generation, "Resource reply failed", &error.to_string());
                Outcome::Failed
            })?;
        }
    }

    /// Measure supplied hosts, then resolve their tables natively, requesting
    /// only the metrics of oversized cells.
    pub(super) async fn hosts(
        &mut self,
        request: &Request,
        hosts: Vec<Host>,
        geometry: [f32; 2],
        cancelled: &mut watch::Receiver<Option<Request>>,
    ) -> Result<Hosted, Outcome> {
        let command = json!({"op":"hosts","request":{"source":self.source,
            "width":geometry[0],"height":geometry[1],"hosts":hosts}});
        self.send(&command, "Host measurement send failed")?;
        let value = self.receive(cancelled).await?;
        if let Some(outcome) = failure(self.generation, "Host measurement failed", &value) {
            return Err(outcome);
        }
        let reply: HostReply = serde_json::from_value(
            value.get("hosted").cloned().unwrap_or_default(),
        )
        .map_err(|error| {
            trace_failure(self.generation, "Invalid host reply", &error.to_string());
            Outcome::Failed
        })?;
        let tables = match reply.tables {
            Some(input) => self.resolve_tables(request, input, cancelled).await?,
            None => Vec::new(),
        };
        Ok(Hosted {
            images_ready: reply.images_ready,
            images: reply.images,
            fits: reply
                .fits
                .into_iter()
                .map(|fit| (fit.element, [fit.width, fit.height]))
                .collect(),
            tables,
        })
    }

    async fn resolve_tables(
        &mut self,
        request: &Request,
        mut input: TableRequest,
        cancelled: &mut watch::Receiver<Option<Request>>,
    ) -> Result<Vec<Resolved>, Outcome> {
        let revision = self.revision.clone().ok_or(Outcome::Failed)?;
        loop {
            if cancelled.has_changed().unwrap_or(true) {
                return Err(Outcome::Superseded);
            }
            let mut tables = std::mem::take(&mut self.tables);
            let book = Arc::clone(&request.reflow);
            let owner = cancelled.clone();
            let revision = revision.clone();
            let (tables, result) = tokio::task::spawn_blocking(move || {
                let result = tables.answer(book, &revision, input, move || {
                    owner.has_changed().unwrap_or(true)
                });
                (tables, result)
            })
            .await
            .map_err(|error| {
                trace_failure(
                    self.generation,
                    "Native table worker failed",
                    &error.to_string(),
                );
                Outcome::Failed
            })?;
            self.tables = tables;
            if cancelled.has_changed().unwrap_or(true) {
                return Err(Outcome::Superseded);
            }
            match result.map_err(|error| {
                trace_failure(
                    self.generation,
                    "Native table layout failed",
                    &error.to_string(),
                );
                Outcome::Failed
            })? {
                Reply::Complete { tables } => return Ok(tables),
                metrics @ Reply::Metrics { .. } => {
                    self.send(
                        &json!({"op":"table_units","batch":metrics}),
                        "Table metric command failed",
                    )?;
                    let value = self.receive(cancelled).await?;
                    if let Some(outcome) =
                        failure(self.generation, "Table metric measurement failed", &value)
                    {
                        return Err(outcome);
                    }
                    let reply: Metrics = serde_json::from_value(
                        value.get("table_metrics").cloned().unwrap_or_default(),
                    )
                    .map_err(|error| {
                        trace_failure(self.generation, "Invalid table metrics", &error.to_string());
                        Outcome::Failed
                    })?;
                    input = TableRequest::Metrics { reply };
                }
            }
        }
    }

    /// Load the exact catalogue faces, or check that the bound objects remain loaded.
    pub(super) async fn residual_faces(
        &mut self,
        proof: Option<&crate::fonts::proof::Proof>,
        cancelled: &mut watch::Receiver<Option<Request>>,
    ) -> Result<bool, Outcome> {
        let faces = proof.map(crate::fonts::proof::Proof::faces);
        self.send(
            &json!({"op":"residual_faces","faces":faces}),
            "Font proof send failed",
        )?;
        let value = self.receive(cancelled).await?;
        if let Some(outcome) = failure(self.generation, "Font proof failed", &value) {
            return Err(outcome);
        }
        Ok(value.get("bound").and_then(Value::as_bool) == Some(true))
    }

    /// Measure new paragraph struts, the footer overhead and one unit batch.
    pub(super) async fn measure(
        &mut self,
        struts: &[Arc<UnitContext>],
        batch: Option<Value>,
        capture: bool,
        cancelled: &mut watch::Receiver<Option<Request>>,
    ) -> Result<Primitives, Outcome> {
        let contexts: Vec<&UnitContext> = struts.iter().map(AsRef::as_ref).collect();
        self.send(
            &json!({"op":"measure","struts":contexts,"batch":batch,"capture":capture}),
            "Measurement send failed",
        )?;
        let value = self.receive(cancelled).await?;
        if let Some(outcome) = failure(self.generation, "Primitive measurement failed", &value) {
            return Err(outcome);
        }
        serde_json::from_value(value).map_err(|error| {
            trace_failure(
                self.generation,
                "Invalid primitive reply",
                &error.to_string(),
            );
            Outcome::Failed
        })
    }

    /// Publish a page packet; with `present`, wait until the owner applied the
    /// spread and its matching header.
    pub(super) async fn pages(
        &mut self,
        mut packet: Value,
        cancelled: &mut watch::Receiver<Option<Request>>,
    ) -> Result<bool, Outcome> {
        packet["op"] = json!("pages");
        packet["token"] = self.token.clone();
        self.send(&packet, "Publication send failed")?;
        let value = self.receive(cancelled).await?;
        if let Some(outcome) = failure(self.generation, "Publication failed", &value) {
            return Err(outcome);
        }
        Ok(value.get("accepted").and_then(Value::as_bool) == Some(true))
    }
}
