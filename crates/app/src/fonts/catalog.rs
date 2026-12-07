//! Source-separated font inventory and revision-qualified browser identities.

use super::{
    assets::{Identity, Resource},
    metadata::{self, Metadata},
};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
#[cfg(target_os = "android")]
use std::path::{Path, PathBuf};

/// Priority for resolving legacy family names; explicit IDs never cross sources.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[cfg_attr(feature = "perf_metrics", derive(serde::Serialize))]
#[cfg_attr(feature = "perf_metrics", serde(rename_all = "snake_case"))]
pub enum SourceKind {
    // Android has an explicit storage/fonts source; desktop discovery is OS-owned.
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    User,
    Bundled,
    System,
}

impl SourceKind {
    /// Stable source key, also used as an i18n-key suffix.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::User => "user",
            Self::Bundled => "bundled",
            Self::System => "system",
        }
    }
}

/// One selectable family from one source, not a randomly chosen font file.
#[cfg_attr(feature = "perf_metrics", derive(serde::Serialize))]
pub struct Family {
    /// Stable source-qualified preference, independent of a file's revision.
    pub id: String,
    /// Human-readable family label, never interpolated into raw CSS.
    pub name: String,
    /// Explicit provenance; legacy names resolve by this source priority.
    pub source: SourceKind,
    /// Safe browser family name including the current face/resource revision.
    pub alias: String,
    /// An upright weight-400 face exists, including a variable-axis instance.
    pub regular: bool,
    pub(super) faces: Vec<Face>,
}

#[cfg_attr(feature = "perf_metrics", derive(serde::Serialize))]
pub(super) struct Face {
    pub resource: String,
    pub meta: Metadata,
}

pub(super) struct Catalog {
    pub families: Vec<Family>,
    pub resources: BTreeMap<String, Resource>,
    pub css: String,
    pub revision: String,
    pub native_inventory: Option<String>,
}

pub(super) fn hash(value: impl AsRef<[u8]>) -> String {
    format!("{:x}", Sha256::digest(value.as_ref()))
}

#[cfg(target_os = "android")]
fn paths(root: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(directory) = pending.pop() {
        let Ok(entries) = std::fs::read_dir(directory) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                pending.push(entry.path());
            } else if kind.is_file()
                && entry
                    .path()
                    .extension()
                    .and_then(|ext| ext.to_str())
                    .is_some_and(|ext| {
                        matches!(
                            ext.to_ascii_lowercase().as_str(),
                            "ttf" | "otf" | "ttc" | "otc"
                        )
                    })
            {
                found.push(entry.path());
            }
        }
    }
    found.sort();
    found.dedup();
    found
}

/// Every native-enumerated font contributes, even when it is unsupported by our picker.
/// Directory fallback can still populate the picker but can never confer snapshot trust.
#[cfg(target_os = "android")]
fn inventory_revision(paths: &[String]) -> Option<String> {
    use std::os::unix::fs::MetadataExt as _;
    if paths.is_empty() {
        return None;
    }
    let mut digest = Sha256::new();
    for path in paths {
        let file = std::fs::metadata(path).ok()?;
        if !file.is_file() || file.len() == 0 {
            return None;
        }
        digest.update(path.len().to_le_bytes());
        digest.update(path.as_bytes());
        digest.update(file.dev().to_le_bytes());
        digest.update(file.ino().to_le_bytes());
        digest.update(file.len().to_le_bytes());
        digest.update(file.mtime().to_le_bytes());
        digest.update(file.mtime_nsec().to_le_bytes());
        digest.update(file.ctime().to_le_bytes());
        digest.update(file.ctime_nsec().to_le_bytes());
    }
    Some(format!("{:x}", digest.finalize()))
}

/// Metadata-only discovery executes in the startup blocking worker.
fn system_database(system_paths: Option<Vec<String>>) -> fontdb::Database {
    let mut db = fontdb::Database::new();
    #[cfg(target_os = "android")]
    {
        let files = system_paths.unwrap_or_else(|| {
            [
                "/system/fonts",
                "/system/font",
                "/product/fonts",
                "/system_ext/fonts",
                "/vendor/fonts",
            ]
            .iter()
            .flat_map(|root| paths(Path::new(root)))
            .map(|path| path.to_string_lossy().into_owned())
            .collect()
        });
        for file in files {
            if let Ok(path) = std::fs::canonicalize(file) {
                if Identity::read(&path).is_some() {
                    // A rejected file is unavailable, never a guessed system CSS name.
                    if db.load_font_file(path).is_err() {
                        continue;
                    }
                }
            }
        }
    }
    #[cfg(not(target_os = "android"))]
    {
        drop(system_paths);
        db.load_system_fonts();
    }
    db
}

pub(super) fn scan(system_paths: Option<Vec<String>>) -> Catalog {
    #[cfg(target_os = "android")]
    let native_inventory = system_paths.as_deref().and_then(inventory_revision);
    #[cfg(not(target_os = "android"))]
    let native_inventory = None;
    let mut catalog = Catalog {
        native_inventory,
        families: Vec::new(),
        resources: BTreeMap::new(),
        css: String::new(),
        revision: String::new(),
    };
    let mut grouped: BTreeMap<(String, SourceKind), Vec<Face>> = BTreeMap::new();
    collect(
        &system_database(system_paths),
        SourceKind::System,
        &mut catalog,
        &mut grouped,
    );
    #[cfg(target_os = "android")]
    {
        let mut users = fontdb::Database::new();
        let root = PathBuf::from(crate::storage::storage_root()).join("fonts");
        if let Ok(root) = root.canonicalize() {
            for path in paths(&root) {
                if Identity::read(&path).is_some() && users.load_font_file(path).is_err() {
                    continue;
                }
            }
        }
        collect(&users, SourceKind::User, &mut catalog, &mut grouped);
    }
    for filename in [
        "LiberationSans-Regular.ttf",
        "LiberationSans-Bold.ttf",
        "LiberationSans-Italic.ttf",
        "LiberationSans-BoldItalic.ttf",
    ] {
        if let Some(bytes) = crate::pdf_reader::asset::standard_font(filename) {
            if let Some(meta) = metadata::read(bytes, 0) {
                let key = hash(bytes);
                catalog
                    .resources
                    .insert(key.clone(), Resource::Embedded(bytes));
                grouped
                    .entry((meta.family.clone(), SourceKind::Bundled))
                    .or_default()
                    .push(Face {
                        resource: key,
                        meta,
                    });
            }
        }
    }
    for ((name, source), mut faces) in grouped {
        // Stable precedence for duplicate faces, independent of directory iteration.
        faces.sort_by(|a, b| {
            a.meta
                .postscript
                .cmp(&b.meta.postscript)
                .then(a.resource.cmp(&b.resource))
        });
        let id = format!("font:{}:{}", source.key(), hash(&name));
        let mut digest = Sha256::new();
        for face in &faces {
            digest.update(face.resource.as_bytes());
            digest.update(face.meta.identity().as_bytes());
        }
        let revision = format!("{:x}", digest.finalize());
        let alias = format!("kavi-font-{}-{}", hash(&id), revision);
        let regular = faces.iter().any(|face| face.meta.regular());
        catalog.families.push(Family {
            id,
            name,
            source,
            alias,
            regular,
            faces,
        });
    }
    catalog.revision = hash(
        catalog
            .families
            .iter()
            .map(|family| family.alias.as_str())
            .collect::<String>(),
    );
    catalog.css = super::css::declarations(&catalog.families);
    #[cfg(feature = "perf_metrics")]
    crate::perf_metrics::record(crate::perf_metrics::Event::FontCatalog {
        families: catalog.families.len(),
        faces: catalog.resources.len(),
        revision: catalog.revision.clone(),
    });
    catalog
}

fn collect(
    db: &fontdb::Database,
    source: SourceKind,
    catalog: &mut Catalog,
    grouped: &mut BTreeMap<(String, SourceKind), Vec<Face>>,
) {
    for face in db.faces() {
        let path = match &face.source {
            fontdb::Source::File(path) | fontdb::Source::SharedFile(path, _) => path,
            fontdb::Source::Binary(_) => continue,
        };
        let Ok(path) = path.canonicalize() else {
            continue;
        };
        let Some(identity) = Identity::read(&path) else {
            continue;
        };
        let Some(meta) = db.with_face_data(face.id, metadata::read).flatten() else {
            continue;
        };
        let resource = hash(format!("{}:{}:{identity:?}", path.display(), face.index));
        catalog.resources.insert(
            resource.clone(),
            Resource::File {
                path,
                index: face.index,
                identity,
            },
        );
        grouped
            .entry((meta.family.clone(), source))
            .or_default()
            .push(Face { resource, meta });
    }
}
