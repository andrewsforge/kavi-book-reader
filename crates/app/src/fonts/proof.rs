//! Certified application-owned first faces for the residual layout admission.
//!
//! A certified unit renders from one catalogue face alone: the reader sheet names
//! that face first, the asset route replied exactly the pinned bytes in this process,
//! and the closed plain repertoire is covered and single-script. Everything else
//! stays residual and keeps the ordinary measurement.

mod cmap;
mod face;
mod gsub;
mod receipt;
mod text;

use super::assets::read_resource;
use super::catalog::{self, Catalog, Face as Declared, Family};
use ebook_engine::metrics::units::UnitInput;
use face::Certified;
use receipt::Receipt;
use std::sync::{Mutex, PoisonError};

/// Schema identity; bumped with any certification rule.
const VERSION: &str = "kavi-font-proof-1";
/// Faces of one family that can be certified together.
const MAX_FACES: usize = 64;
/// Exact bytes read for one proof.
const MAX_BYTES: usize = 64 * 1024 * 1024;

/// Descriptor identity of one certified `@font-face` declaration.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize)]
pub struct FaceSpec {
    /// Opaque catalogue alias; never a family name or a path.
    family: String,
    /// Exact CSS `font-weight` descriptor of the declaration.
    weight: String,
    /// Exact CSS `font-style` descriptor of the declaration.
    style: String,
    /// Exact CSS `font-stretch` descriptor of the declaration.
    stretch: String,
}

/// Certified first faces of the reader roles of one layout.
#[derive(Clone, Debug)]
pub struct Proof {
    /// Deterministically sorted; a measurement index selects one entry.
    specs: Vec<FaceSpec>,
    /// Evidence of the same faces in `specs` order.
    faces: Vec<Certified>,
    fingerprint: String,
}

// One remembered result: layouts repeat the same four stacks while a book is open.
static REMEMBERED: Mutex<Option<([String; 4], Option<Proof>)>> = Mutex::new(None);

/// Certify the first catalogue family of each reader role.
///
/// Returns `None` while the catalogue is unavailable and when no role starts with a
/// certifiable catalogue face; such layouts keep the ordinary path. A role whose
/// first family is not certified keeps its units residual.
pub async fn prepare(families: &[String; 4]) -> Option<Proof> {
    super::CATALOG.get()?;
    if let Some(found) = remembered(families) {
        return Some(found);
    }
    let owned = families.to_owned();
    tokio::task::spawn_blocking(move || {
        // One bounded worker reads the faces one by one: it shares the asset route's
        // storage instead of competing with the WebView's own concurrent font loads.
        let found = build(&owned);
        remember(&owned, found.clone());
        found
    })
    .await
    .ok()
    .flatten()
}

/// Record one actual `/kavi-font/` reply; the reply itself never depends on the evidence.
pub(super) fn replied(key: &str, bytes: &[u8]) {
    let _ = receipt::observe(key, bytes, true);
}

impl Proof {
    /// Descriptor identities, deterministically sorted and without duplicates.
    #[must_use]
    pub fn faces(&self) -> &[FaceSpec] {
        &self.specs
    }

    /// Identity of the schema, the descriptors and the exact certified bytes.
    #[must_use]
    pub fn fingerprint(&self) -> &str {
        &self.fingerprint
    }

    /// Whether the same-document objects were really loaded from the certified bytes:
    /// every declared face was replied by the asset route in this process, and no
    /// different bytes were observed for it before or after.
    #[must_use]
    pub fn served(&self) -> bool {
        self.faces
            .iter()
            .all(|face| receipt::state(&face.key) == Some(Receipt::Served))
    }

    /// Whether a plain single-script unit is rendered by the indexed face alone.
    #[must_use]
    pub fn covers(&self, face: u16, input: &UnitInput) -> bool {
        self.faces
            .get(usize::from(face))
            .is_some_and(|certified| certified.covers(input))
    }
}

/// Certify the families named first by the reader roles.
fn build(families: &[String; 4]) -> Option<Proof> {
    let catalog = super::CATALOG.get()?;
    let mut selected: Vec<&Family> = Vec::with_capacity(families.len());
    for stack in families {
        let first = first_family(stack);
        if let Some(family) =
            first.and_then(|first| catalog.families.iter().find(|family| family.alias == first))
        {
            if selected.iter().all(|known| known.alias != family.alias) {
                selected.push(family);
            }
        }
    }
    // Families are independent; their order is fixed by the opaque alias.
    selected.sort_by(|left, right| left.alias.cmp(&right.alias));
    let count: usize = selected.iter().map(|family| family.faces.len()).sum();
    let mut specs: Vec<FaceSpec> = Vec::with_capacity(count);
    let mut faces: Vec<Certified> = Vec::with_capacity(count);
    for family in selected {
        let Some(certified) = certify_family(catalog, family) else {
            trace_residual(&family.alias);
            continue;
        };
        for (spec, face) in certified {
            specs.push(spec);
            faces.push(face);
        }
    }
    if faces.is_empty() {
        return None;
    }
    let fingerprint = fingerprint(&specs, &faces);
    Some(Proof {
        specs,
        faces,
        fingerprint,
    })
}

/// Certify every face of one family, or leave the whole family residual.
fn certify_family(catalog: &Catalog, family: &Family) -> Option<Vec<(FaceSpec, Certified)>> {
    // A variable instance is matched by a range instead of exact descriptors.
    if family.faces.is_empty()
        || family.faces.len() > MAX_FACES
        || family
            .faces
            .iter()
            .any(|declared| !declared.meta.axes.is_empty())
    {
        return None;
    }
    let mut certified: Vec<(FaceSpec, Certified)> = Vec::with_capacity(family.faces.len());
    let mut total: usize = 0;
    for declared in &family.faces {
        let resource = catalog.resources.get(&declared.resource)?;
        let spec = declaration(&family.alias, declared, &catalog.css)?;
        // The same bounded read the asset route performs, including a collection member.
        let bytes = read_resource(resource)?;
        total = total.checked_add(bytes.len())?;
        if total > MAX_BYTES {
            return None;
        }
        // A different instance already replied in this process cannot be proven identical.
        if receipt::observe(&declared.resource, &bytes, false)? == Receipt::Conflicted {
            return None;
        }
        certified.push((spec, Certified::certify(&declared.resource, &bytes)?));
    }
    // The same-document check needs one declaration per descriptor identity.
    certified.sort_by(|(left, _), (right, _)| left.cmp(right));
    if certified.windows(2).any(|pair| pair[0].0 == pair[1].0) {
        return None;
    }
    Some(certified)
}

/// Descriptor identity of one declaration, only when the catalogue injected exactly it.
fn declaration(alias: &str, declared: &Declared, css: &str) -> Option<FaceSpec> {
    let weight = f32::from(declared.meta.effective_weight).to_string();
    let style = if declared.meta.italic {
        "italic"
    } else if declared.meta.oblique {
        "oblique"
    } else {
        "normal"
    };
    let stretch = format!("{}%", declared.meta.width);
    let family = alias;
    let resource = &declared.resource;
    let rule = format!(
        "@font-face{{font-family:'{family}';src:url('/kavi-font/{resource}');\
         font-weight:{weight};font-style:{style};font-stretch:{stretch};font-display:swap;}}"
    );
    css.contains(&rule).then(|| FaceSpec {
        family: family.to_owned(),
        weight,
        style: style.to_owned(),
        stretch,
    })
}

/// First family of a stack produced by `fonts::stack`: a quoted name or a bare generic.
fn first_family(stack: &str) -> Option<&str> {
    let stack = stack.trim();
    if let Some(quoted) = stack.strip_prefix('"') {
        let end = quoted.find('"')?;
        let tail = &quoted[end + 1..];
        return (tail.is_empty() || tail.starts_with(',')).then_some(&quoted[..end]);
    }
    let end = stack.find(',').unwrap_or(stack.len());
    Some(stack[..end].trim_end())
}

/// Bind the schema, the descriptors and the exact bytes of every certified face.
fn fingerprint(specs: &[FaceSpec], faces: &[Certified]) -> String {
    let mut identity = Vec::with_capacity(faces.len() * 192 + VERSION.len() + 1);
    identity.extend_from_slice(VERSION.as_bytes());
    for (spec, face) in specs.iter().zip(faces) {
        // The fields contain no separator: the alias and descriptors are opaque or numeric.
        let record = format!(
            "|{family}|{weight}|{style}|{stretch}|",
            family = spec.family,
            weight = spec.weight,
            style = spec.style,
            stretch = spec.stretch
        );
        identity.extend_from_slice(record.as_bytes());
        identity.extend_from_slice(&face.digest);
    }
    catalog::hash(&identity)
}

fn remembered(families: &[String; 4]) -> Option<Proof> {
    let remembered = REMEMBERED.lock().unwrap_or_else(PoisonError::into_inner);
    remembered
        .as_ref()
        .filter(|(known, _)| known == families)
        .and_then(|(_, found)| found.clone())
}

fn remember(families: &[String; 4], found: Option<Proof>) {
    *REMEMBERED.lock().unwrap_or_else(PoisonError::into_inner) = Some((families.to_owned(), found));
}

ebook_engine::traceable_const! {
#[allow(unused_variables, reason = "release builds compile the trace away")]
fn trace_residual(family: &str) {
    #[cfg(all(debug_assertions, feature = "trace_logs"))]
    tracing::debug!(family, "Font family remains residual");
}
}
