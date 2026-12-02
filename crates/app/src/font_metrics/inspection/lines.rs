//! Bounded manual line inspection through the production generator and emitter.

use super::*;
use ebook_engine::linebreak::cursor::text::{Entry, Layout, Paragraph, Step};
use ebook_engine::metrics::units::UnitExtent;
use ebook_engine::source::Scope;

pub(super) async fn inspect(
    source: &ReflowBook,
    eval: &mut document::Eval,
    demand: &Demand,
    emitter: &mut UnitEmitter<'_, '_>,
) -> Result<(), String> {
    let started = std::time::Instant::now();
    let index = &source.source.index;
    let mut paragraphs: Vec<Vec<Entry>> = Vec::new();
    for block in demand.start..(demand.start + demand.count).min(index.blocks.len()) {
        for unit in units(index, block).ok_or("Unknown line inspection block")? {
            if unit.kind == UnitKind::Object {
                return Err("Line inspection requires text-only source".into());
            }
            let input = emitter.emit(&unit)?;
            let note = if unit.kind == UnitKind::Marker {
                index
                    .links
                    .iter()
                    .find(|link| {
                        link.kind == ebook_engine::dom::LinkKind::Note
                            && index
                                .element_range(link.element)
                                .is_some_and(|range| range.start == unit.source.start)
                    })
                    .and_then(|link| index.target(link.href.trim_start_matches('#')))
                    .and_then(|range| match range.start.scope {
                        Scope::Note(note) => Some(note),
                        Scope::Body => None,
                    })
            } else {
                None
            };
            if paragraphs
                .last()
                .is_none_or(|items| items[0].unit.element != unit.element)
            {
                paragraphs.push(Vec::new());
            }
            paragraphs
                .last_mut()
                .ok_or("Missing line inspection paragraph")?
                .push(Entry {
                    unit,
                    input,
                    object: None,
                    note,
                });
        }
    }
    let requests: Result<Vec<_>, String> = paragraphs
        .iter()
        .map(|items| {
            let context = items
                .iter()
                .find_map(|entry| entry.input.as_ref())
                .ok_or("No text measurement context")?;
            Ok(json!({"element":items[0].unit.element,"context":context.context.as_ref()}))
        })
        .collect();
    eval.send(json!({"op":"struts","rows":requests?}))
        .map_err(|e| e.to_string())?;
    let struts: Vec<UnitExtent> = eval.recv().await.map_err(|e| e.to_string())?;
    if struts.len() != paragraphs.len() {
        return Err("Invalid paragraph strut count".into());
    }
    let preparing = std::time::Instant::now();
    let mut prepared = Vec::new();
    for (entries, strut) in paragraphs.into_iter().zip(struts) {
        let element = entries[0].unit.element;
        let context = entries
            .iter()
            .find_map(|entry| entry.input.as_ref())
            .ok_or("Missing line context")?
            .context
            .clone();
        let style = emitter.style(element, context.note)?;
        let paragraph = Paragraph::new(
            entries,
            Layout {
                width: demand.width - style.horizontal_inset(),
                indent: style.text_indent,
                strut,
                before: style.before(),
                after: style.after(),
                align: style.align,
            },
        )?;
        prepared.push((element, context, paragraph));
    }
    let mut generation = preparing.elapsed();
    let mut cache = UnitMetrics::default();
    let mut measured = 0;
    let mut bytes = 0;
    let mut requests = 0;
    let mut rows = Vec::new();
    let mut line_count = 0;
    for i in 0..prepared.len() {
        let mut html = String::new();
        let mut lines = Vec::new();
        loop {
            let step_start = std::time::Instant::now();
            let step = prepared[i].2.advance(&cache, false)?;
            generation += step_start.elapsed();
            match step {
                Step::Progress => {}
                Step::NeedMetrics => {
                    let batch = cache
                        .request(
                            prepared
                                .iter()
                                .flat_map(|(_, _, p)| p.entries())
                                .filter_map(|entry| entry.input.as_ref()),
                            128,
                            65536,
                        )?
                        .ok_or("Missing metric demand made no progress")?;
                    measured += batch.inputs.len();
                    requests += 1;
                    bytes += serde_json::to_vec(batch).map_err(|e| e.to_string())?.len();
                    eval.send(json!({"op":"units","batch":batch}))
                        .map_err(|e| e.to_string())?;
                    let reply: serde_json::Value = eval.recv().await.map_err(|e| e.to_string())?;
                    if reply.get("error").is_some()
                        || reply.get("stale").is_some()
                        || reply.get("closed").is_some()
                    {
                        return Err(reply.to_string());
                    }
                    cache.accept(
                        serde_json::from_value::<UnitReply>(reply).map_err(|e| e.to_string())?,
                    )?;
                }
                Step::Line(line) => {
                    let emission = std::time::Instant::now();
                    html.push_str(&ebook_engine::html::line::emit(
                        &line,
                        prepared[i].2.entries(),
                    )?);
                    lines.push(json!({"source":format!("{:?}",line.source),"advance":line.advance,"offset":line.offset,
                        "height":line.height,"ascent":line.ascent,"descent":line.descent,"final":line.final_line,"break":line.explicit_break,
                        "notes":format!("{:?}",line.notes),"runs":line.runs.iter().map(|run|json!({"unit":run.unit,"advance":run.advance,"spacing":run.spacing})).collect::<Vec<_>>()}));
                    generation += emission.elapsed();
                }
                Step::Done => break,
                _ => return Err("Measured line inspection failed to progress".into()),
            }
        }
        line_count += lines.len();
        let (element, context, _) = &prepared[i];
        let resources = ebook_engine::html::subtree::Resources {
            url: &|href| source.resources.url(href),
            fit: &|_| None,
        };
        rows.push(json!({"element":element,"natural":ebook_engine::html::measurement::inspection_element(&source.source,*element,&resources)?,"context":context.as_ref(),"html":html,"lines":lines}));
    }
    tracing::info!(
        distinct = measured,
        bytes,
        requests,
        measured_ms = started.elapsed().saturating_sub(generation).as_secs_f64() * 1000.0,
        generation_ms = generation.as_secs_f64() * 1000.0,
        complete_ms = started.elapsed().as_secs_f64() * 1000.0,
        lines = line_count,
        "Native text lines generated"
    );
    eval.send(json!({"op":"lines","rows":rows}))
        .map_err(|e| e.to_string())?;
    let result: serde_json::Value = eval.recv().await.map_err(|e| e.to_string())?;
    tracing::info!(result=%result,"Native text line appearance inspection");
    Ok(())
}
