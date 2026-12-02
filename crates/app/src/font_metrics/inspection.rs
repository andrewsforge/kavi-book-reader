//! Manually invoked, bounded inspection using the loaded source and real unit APIs.

mod lines;
mod lines_script;
mod script;

use crate::{
    book_loader::{BookContent, LoadedBook, ReflowBook},
    fonts,
    settings::Settings,
};
use dioxus::prelude::*;
use ebook_engine::html::units::UnitEmitter;
use ebook_engine::metrics::units::{UnitInput, UnitMetrics, UnitReply};
use ebook_engine::source::text::units::{units, UnitKind};
use ebook_engine::style::reader::{ReaderStyle, BASE_CSS, FOOT_CSS};
use serde::Deserialize;
use serde_json::json;

#[derive(Deserialize)]
struct Demand {
    source: String,
    start: usize,
    count: usize,
    width: f32,
    root: f32,
    #[serde(default)]
    lines: bool,
}

#[derive(Deserialize)]
struct RangeRequest {
    source: String,
    start: usize,
    count: usize,
    #[serde(default)]
    lines: bool,
}

struct Channel(document::Eval);
impl Drop for Channel {
    fn drop(&mut self) {
        let _ = self.0.send(json!({"op":"stop"}));
    }
}

/// Start one explicitly requested inspection, using the existing page-report trigger.
#[tracing::instrument(skip_all)]
pub(crate) fn start(settings: ReadSignal<Settings>, loaded: Signal<LoadedBook>, request: &str) {
    let Ok(request) = serde_json::from_str::<RangeRequest>(request) else {
        return;
    };
    let cfg: Settings = (*settings.peek()).clone();
    let Some(BookContent::Reflow(source)) = loaded.peek().content.clone() else {
        return;
    };
    if !cfg.paged
        || request.source != source.source_id.to_string()
        || request.count == 0
        || request.count > 64
    {
        return;
    }
    spawn(async move {
        let script = script::operation(
            source.source_id,
            request.start,
            request.count,
            request.lines,
        );
        let mut channel = Channel(document::eval(&script));
        let result = match channel.0.recv::<Demand>().await {
            Ok(demand) => inspect(&source, &cfg, &mut channel.0, demand).await,
            Err(error) => Err(error.to_string()),
        };
        if let Err(error) = result {
            tracing::warn!(%error, "Text unit inspection failed");
        } else {
            let _ = channel.0.recv::<serde_json::Value>().await;
        }
    });
}

async fn inspect(
    source: &std::sync::Arc<ReflowBook>,
    cfg: &Settings,
    eval: &mut document::Eval,
    demand: Demand,
) -> Result<(), String> {
    if demand.source != source.source_id.to_string()
        || demand.count == 0
        || demand.count > 64
        || !demand.width.is_finite()
        || demand.width <= 0.0
        || !demand.root.is_finite()
        || demand.root <= 0.0
    {
        return Err("Invalid text inspection demand".into());
    }
    let started = std::time::Instant::now();
    let description = ReaderStyle {
        font_size: f32::from(cfg.size_body),
        line_height: f32::from(cfg.line_height) / 100.0,
        note_line_height: f32::from(cfg.note_line_height) / 100.0,
        heading_scale: f32::from(cfg.scale_heading) / 100.0,
        note_scale: f32::from(cfg.scale_note) / 100.0,
        verse_scale: f32::from(cfg.scale_verse) / 100.0,
        root_size: demand.root,
    };
    let body = fonts::stack(&cfg.font_body);
    let theme = description.theme_css(
        &fonts::stack(&cfg.font_heading),
        &fonts::stack(&cfg.font_verse),
        &fonts::stack(&cfg.font_note),
    );
    let sheets = [BASE_CSS, &theme, FOOT_CSS, &source.book_css];
    let index = &source.source.index;
    let mut emitter = UnitEmitter::new(
        &source.source,
        &sheets,
        description.root(),
        &body,
        demand.width,
    );
    if demand.lines {
        return lines::inspect(source, eval, &demand, &mut emitter).await;
    }
    let mut inputs = Vec::<UnitInput>::new();
    let mut kinds = Vec::new();
    let mut groups = Vec::<(usize, Vec<usize>)>::new();
    for block in demand.start..(demand.start + demand.count).min(index.blocks.len()) {
        for unit in units(index, block).ok_or("Unknown source block")? {
            if matches!(unit.kind, UnitKind::Object | UnitKind::Break) {
                return Err(
                    "Inspection requires text-only paragraphs without explicit breaks".into(),
                );
            }
            let input = emitter.emit(&unit)?.ok_or("Missing text input")?;
            let entry = inputs.len();
            inputs.push(input);
            kinds.push(unit.kind);
            if groups
                .last()
                .is_none_or(|(element, _)| *element != unit.element)
            {
                groups.push((unit.element, Vec::new()));
            }
            groups.last_mut().ok_or("Missing text group")?.1.push(entry);
        }
    }
    if inputs.is_empty() {
        return Err("No text units in inspection range".into());
    }
    let mut cache = UnitMetrics::default();
    let mut measured = 0;
    let mut bytes = 0;
    loop {
        let Some(batch) = cache.request(&inputs, 128, 65536)? else {
            break;
        };
        measured += batch.inputs.len();
        bytes += serde_json::to_vec(batch).map_err(|e| e.to_string())?.len();
        eval.send(json!({"op":"units", "batch":batch}))
            .map_err(|e| e.to_string())?;
        let reply: serde_json::Value = eval.recv().await.map_err(|e| e.to_string())?;
        if reply.get("stale").and_then(serde_json::Value::as_bool) == Some(true)
            || reply.get("closed").and_then(serde_json::Value::as_bool) == Some(true)
        {
            return Err("Text measurement superseded".into());
        }
        if let Some(error) = reply.get("error") {
            return Err(error.to_string());
        }
        cache.accept(serde_json::from_value::<UnitReply>(reply).map_err(|e| e.to_string())?)?;
    }
    let acquisition_ms = started.elapsed().as_secs_f64() * 1000.0;
    let mut rows = Vec::new();
    let resources = ebook_engine::html::subtree::Resources {
        url: &|href| source.resources.url(href),
        fit: &|_| None,
    };
    for (element, entries) in groups {
        let first = &inputs[entries[0]];
        let left = entries
            .iter()
            .position(|&entry| kinds[entry] != UnitKind::Space)
            .unwrap_or(entries.len());
        let right = entries
            .iter()
            .rposition(|&entry| kinds[entry] != UnitKind::Space)
            .map_or(left, |i| i + 1);
        let fragments: Result<Vec<_>, String> = entries[left..right]
            .iter()
            .copied()
            .map(|entry| {
                let input = &inputs[entry];
                let extent = cache.get(input).ok_or("Unmeasured inspection unit")?;
                Ok(json!({"html":input.html, "extent":extent}))
            })
            .collect();
        rows.push(
            json!({"element":element,"natural":ebook_engine::html::measurement::inspection_element(&source.source,element,&resources)?,"note":first.context.note,"ancestors":first.context.ancestors,
            "closing":first.context.closing,"units":fragments?}),
        );
    }
    tracing::info!(
        units = inputs.len(),
        distinct = measured,
        bytes,
        acquisition_ms,
        "Text units measured"
    );
    eval.send(json!({"op":"inspect", "rows":rows}))
        .map_err(|e| e.to_string())?;
    let reply: serde_json::Value = eval.recv().await.map_err(|e| e.to_string())?;
    tracing::info!(result=%reply, "Text unit appearance inspection");
    Ok(())
}
