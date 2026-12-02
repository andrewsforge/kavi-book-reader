//! Optional human values never expose custom definitions, templates, transport routes or JSON keys.

use super::{html, Projection, Raw, VALUE_BYTES};
use serde_json::Value;

pub(super) fn extended(output: &mut Projection, fields: &Raw) {
    if let Some(value) = &fields.comments {
        comments(output, value);
    }
    if let Some(value) = &fields.identifiers {
        if let Some(values) = value.as_object() {
            for (kind, value) in values {
                if value.is_null() {
                    continue;
                }
                if let Some(value) = value.as_str() {
                    output.add(kind.clone());
                    output.add(value.to_owned());
                    output.add(format!("{kind}:{value}"));
                } else {
                    output.complete = false;
                }
            }
        } else if !value.is_null() {
            output.complete = false;
        }
    }
    if let Some(value) = &fields.user_metadata {
        if let Some(values) = value.as_object() {
            for definition in values.values() {
                let Some(definition) = definition.as_object() else {
                    output.complete = false;
                    continue;
                };
                let Some(value) = definition.get("#value#").filter(|value| !value.is_null()) else {
                    continue;
                };
                match definition.get("datatype").and_then(Value::as_str) {
                    Some("comments") => comments(output, value),
                    Some("rating") => {
                        if let Some(value) = value
                            .as_f64()
                            .filter(|value| value.is_finite() && (0.0..=10.0).contains(value))
                        {
                            output.add((value / 2.0).to_string());
                        } else {
                            output.complete = false;
                        }
                    }
                    Some("int" | "float") if !value.is_number() => output.complete = false,
                    Some("bool") if !value.is_boolean() => output.complete = false,
                    _ => output.human(value, 0),
                }
            }
        } else if !value.is_null() {
            output.complete = false;
        }
    }
}

fn comments(output: &mut Projection, value: &Value) {
    match value {
        Value::Null => {}
        Value::String(value) if value.len() <= VALUE_BYTES => output.add(html::plain(value)),
        _ => output.complete = false,
    }
}
