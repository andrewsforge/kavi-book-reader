//! Source-validated exact category links are independent of human field coverage.

use super::{categories, tags, Kind, Member, Projection, RawBook, Record, Session, Source};

pub(super) fn prepare(
    output: &mut Projection,
    raw: &RawBook,
    record: &Record,
    source: &Source,
    session: &Session,
) {
    let mappings = raw
        .search
        .category_urls
        .as_ref()
        .and_then(serde_json::Value::as_object);
    for key in ["authors", "series", "publisher", "tags"] {
        let values = mappings
            .and_then(|values| values.get(key))
            .and_then(serde_json::Value::as_object);
        if let Some(values) = values {
            for (name, link) in values {
                let Some(link) = link.as_str() else {
                    output.memberships_complete = false;
                    continue;
                };
                let route = match key {
                    "authors" => categories::routes::membership(source, Kind::Authors, link),
                    "series" => categories::routes::membership(source, Kind::Series, link),
                    "publisher" => categories::routes::membership(source, Kind::Publisher, link),
                    _ => tags::validate_membership(session, source, link)
                        .and_then(|()| session.resolve(link)),
                };
                match route {
                    Ok(url) if name.len() <= 8192 && !name.contains('\0') => {
                        output.members.push(Member {
                            kind: key.to_owned(),
                            name: name.clone(),
                            url: url.to_string(),
                        });
                    }
                    _ => output.memberships_complete = false,
                }
            }
        } else {
            output.memberships_complete = false;
        }
    }
    if record.tags.iter().any(|tag| {
        !output
            .members
            .iter()
            .any(|member| member.kind == "tags" && &member.name == tag)
    }) {
        output.memberships_complete = false;
    }
}
