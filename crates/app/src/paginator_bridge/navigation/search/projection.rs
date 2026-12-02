//! Native conversion of original match ranges into supplied local UTF-16 ranges.

use super::{Column, Origin};
use ebook_engine::{
    search::Hit,
    source::{Address, Scope, SourceIndex},
};
use serde_json::{json, Value};

fn byte(text: &str, unit: usize) -> Option<usize> {
    let mut units = 0;
    for (at, ch) in text.char_indices() {
        if units == unit {
            return Some(at);
        }
        units += ch.len_utf16();
    }
    (units == unit).then_some(text.len())
}

fn address(index: &SourceIndex, point: [u64; 4]) -> Option<Address> {
    let scope = if point[0] == 0 {
        Scope::Body
    } else {
        Scope::Note(u32::try_from(point[0] - 1).ok()?)
    };
    let block = u32::try_from(point[1]).ok()?;
    let atom = u32::try_from(point[2]).ok()?;
    let atoms = index.atoms(index.block_index(scope, block)?)?;
    let offset = if let Some(record) = atoms.get(atom as usize) {
        let text = index.text.get(record.text.clone())?;
        if text.is_empty() {
            usize::try_from(point[3]).ok()?.min(1)
        } else {
            byte(text, usize::try_from(point[3]).ok()?)?
        }
    } else if atom as usize == atoms.len() && point[3] == 0 {
        0
    } else {
        return None;
    };
    Some(Address {
        scope,
        block,
        atom,
        byte: offset,
    })
}

pub(super) fn origin(index: &SourceIndex, origin: &Origin) -> Option<Address> {
    if let Some(point) = origin.point {
        let start = address(index, point)?;
        if origin.delta == 0 {
            return Some(start);
        }
        let block = index.block_index(start.scope, start.block)?;
        let from = index.text_offset(start)?;
        let end = index.blocks[block].text.end;
        let offset = from + byte(index.text.get(from..end)?, origin.delta)?;
        return index.text_address(block, offset, false);
    }
    let node = origin.node?;
    if let Some(child) = origin.child {
        let run = index
            .runs
            .iter()
            .find(|run| run.parent == node && run.child == child)?;
        let offset = run.text.start + byte(index.text.get(run.text.clone())?, origin.unit)?;
        let range = index.run_range(index.runs.iter().position(|item| std::ptr::eq(item, run))?)?;
        index.text_address(
            index.block_index(range.start.scope, range.start.block)?,
            offset,
            false,
        )
    } else {
        index.element_range(node).map(|range| range.start)
    }
}

pub(super) fn first(index: &SourceIndex, hit: &Hit) -> Value {
    parts(index, hit).into_iter().next().unwrap_or(Value::Null)
}

pub(super) fn address_dom(index: &SourceIndex, address: Address) -> Value {
    let Some(block) = index.block_index(address.scope, address.block) else {
        return Value::Null;
    };
    let Some(from) = index.text_offset(address) else {
        return Value::Null;
    };
    let to = index.text[from..]
        .chars()
        .next()
        .map_or(from, |ch| from + ch.len_utf8());
    first(
        index,
        &Hit {
            range: ebook_engine::source::SourceRange {
                start: address,
                end: address,
            },
            block,
            bytes: from..to,
        },
    )
}

fn parts(index: &SourceIndex, hit: &Hit) -> Vec<Value> {
    let start = index
        .runs
        .partition_point(|run| run.text.end <= hit.bytes.start);
    let mut out = Vec::new();
    for run in &index.runs[start..] {
        if run.text.start >= hit.bytes.end {
            break;
        }
        let from = hit.bytes.start.max(run.text.start);
        let to = hit.bytes.end.min(run.text.end);
        if from < to {
            let a = index.text[run.text.start..from].encode_utf16().count();
            let b = a + index.text[from..to].encode_utf16().count();
            out.push(json!([run.parent, run.child, a, b]));
        }
    }
    out
}

pub(super) fn paint(
    index: &SourceIndex,
    hits: &[Hit],
    columns: &[Column],
    visible: &[usize],
) -> Value {
    let mut pages = Vec::with_capacity(columns.len());
    for column in columns {
        let mut ranges = Vec::new();
        for map in &column.map {
            if map[9] > 1 {
                continue;
            }
            let (Some(start), Some(end)) = (
                address(index, [map[0], map[1], map[2], map[3]]),
                address(index, [map[0], map[4], map[5], map[6]]),
            ) else {
                continue;
            };
            let (Some(from), Some(to)) = (index.text_offset(start), index.text_offset(end)) else {
                continue;
            };
            let first = hits.partition_point(|hit| hit.bytes.end <= from);
            for (id, hit) in hits.iter().enumerate().skip(first) {
                if hit.bytes.start >= to {
                    break;
                }
                if hit.range.start.scope != start.scope || hit.range.start.block != start.block {
                    continue;
                }
                let a = hit.bytes.start.max(from);
                let b = hit.bytes.end.min(to);
                if a >= b {
                    continue;
                }
                let (local_from, local_to) = if map[9] == 1 {
                    (map[7], map[8])
                } else {
                    let delta = index.text[from..a].encode_utf16().count() as u64;
                    (
                        map[7] + delta,
                        map[7] + delta + index.text[a..b].encode_utf16().count() as u64,
                    )
                };
                if local_from < local_to && local_to <= map[8] {
                    ranges.push(json!([id, local_from, local_to]));
                }
            }
        }
        pages.push(json!({"page":column.page,"ranges":ranges}));
    }
    let mut scroll = Vec::new();
    for block in visible {
        let first = hits.partition_point(|hit| hit.block < *block);
        for (id, hit) in hits
            .iter()
            .enumerate()
            .skip(first)
            .take_while(|(_, hit)| hit.block == *block)
        {
            scroll.push(json!({"id":id,"parts":parts(index,hit)}));
        }
    }
    json!({"pages":pages,"scroll":scroll})
}
