//! Join server language IDs/codes with authorized localized category labels once per metadata load.

use super::{Error, Session, Source};
use serde::Deserialize;
use std::collections::BTreeMap;

pub(super) type Labels = BTreeMap<String, String>;

pub(super) fn retained(labels: Option<&Labels>) -> usize {
    labels.map_or(0, |labels| {
        labels
            .iter()
            .map(|(code, name)| code.len() + name.len())
            .sum()
    })
}
#[derive(Deserialize)]
struct Item {
    name: String,
    url: String,
}
#[derive(Deserialize)]
struct Page {
    base_url: String,
    offset: u64,
    num: u64,
    total_num: u64,
    sort: String,
    sort_order: String,
    items: Vec<Item>,
}

pub(super) async fn load(session: &mut Session, source: &Source) -> Result<Labels, Error> {
    let mut map = session.endpoint(&["interface-data", "field-id-map", "languages"])?;
    map.query_pairs_mut()
        .append_pair("library_id", source.library());
    let codes: BTreeMap<String, String> = session.json(map, 2_097_152).await?;
    if codes.len() > 10_000
        || codes
            .values()
            .any(|code| code.len() > 128 || code.is_empty() || code.chars().any(char::is_control))
    {
        return Err(Error::Compatibility);
    }
    let base = session.endpoint(&["ajax", "category", "6c616e677561676573", source.library()])?;
    let stem = session.endpoint(&["ajax", "books_in", "6c616e677561676573"])?;
    let mut labels = Labels::new();
    let mut offset = 0;
    let mut total = None;
    let mut bytes = 0_usize;
    loop {
        let mut url = base.clone();
        url.query_pairs_mut()
            .append_pair("num", "128")
            .append_pair("offset", &offset.to_string())
            .append_pair("sort", "name")
            .append_pair("sort_order", "asc");
        let page: Page = session.json(url, 2_097_152).await?;
        if page.offset != offset
            || page.num != page.items.len() as u64
            || page.num > 128
            || page.total_num > 10_000
            || page.num + offset > page.total_num
            || (page.num == 0 && offset < page.total_num)
            || total.is_some_and(|old| old != page.total_num)
            || page.sort != "name"
            || page.sort_order != "asc"
            || session.resolve(&page.base_url)? != base
        {
            return Err(Error::Compatibility);
        }
        total = Some(page.total_num);
        for item in page.items {
            let url = session.resolve(&item.url)?;
            let rest = url
                .path()
                .strip_prefix(&format!("{}/", stem.path()))
                .ok_or(Error::Compatibility)?;
            let encoded = rest.split('/').next().ok_or(Error::Compatibility)?;
            if encoded.is_empty()
                || encoded.len() > 32
                || !encoded.len().is_multiple_of(2)
                || !encoded.bytes().all(|byte| byte.is_ascii_hexdigit())
                || session.endpoint(&[
                    "ajax",
                    "books_in",
                    "6c616e677561676573",
                    encoded,
                    source.library(),
                ])? != url
            {
                return Err(Error::Compatibility);
            }
            let id = (0..encoded.len())
                .step_by(2)
                .map(|i| {
                    u8::from_str_radix(&encoded[i..i + 2], 16).map_err(|_| Error::Compatibility)
                })
                .collect::<Result<Vec<_>, _>>()?;
            let id = String::from_utf8(id).map_err(|_| Error::Compatibility)?;
            let code = codes.get(&id).ok_or(Error::Compatibility)?;
            if item.name.is_empty()
                || item.name.len() > 8192
                || item.name.chars().any(char::is_control)
                || labels.contains_key(code)
            {
                return Err(Error::Compatibility);
            }
            bytes += code.len() + item.name.len();
            if bytes > 134_217_728 {
                return Err(Error::ScopeLimit);
            }
            labels.insert(code.clone(), item.name);
        }
        offset += page.num;
        if offset == page.total_num {
            return Ok(labels);
        }
    }
}
