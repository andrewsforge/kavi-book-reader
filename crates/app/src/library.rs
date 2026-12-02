//! Local library: book model, cache and background folder scanning.
//!
//! The source of truth is the `Settings.library_dir` folder; the cache
//! (`library.redb` in the profile) only speeds up repeated scans and is
//! invalidated by `path + mtime`.

pub mod backend;
pub mod calibre_catalogue;
pub mod creds;
pub mod delete;
pub mod local_lazy;
pub mod scan;

use base64::Engine as _;
use redb::{Database, ReadableTable, TableDefinition};
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

use crate::settings;

const TABLE: TableDefinition<&str, &str> = TableDefinition::new("books");
/// Library roots for which a full scan has ALREADY been performed (P-011):
/// key is `root_key`, value is the unix completion time. Repeated opens
/// show the cache without re-scanning to conserve battery and CPU resources;
/// re-sync happens only on "Refresh" or a new root (first connection).
const SYNCED: TableDefinition<&str, u64> = TableDefinition::new("synced");
/// Currently open folder of the "Folders" mode, scoped per library (P-011):
/// key is the library id; when switching libraries and on a cold start the
/// "Folders" view opens at the remembered position.
const FOLDER_POS: TableDefinition<u32, &str> = TableDefinition::new("folder_pos");

/// Schema version of the metadata extracted from a book. A cache entry with a
/// version OLDER than the current one is considered stale: `cache_get` rejects
/// it even when `mtime` matches, and the scan recreates the entry via the new
/// (lazy) path. It grows when the scan starts extracting MORE fields —
/// otherwise the old cache "hides" them (this is why the series volume number
/// did not appear while the entry counted as valid by mtime).
/// v1 — added `series`/`series_num` and lazy covers (P-011).
/// v2 — local `.fb2.zip` cover (extracting the embedded fb2): v1 entries for
/// such books had no cover and need to be recreated.
/// v3 — file size added to invalidation (the `size` field): v2 entries do not
/// store it, one re-sync is needed to fill it in.
/// v4 — cover source (`cover_src`) is stored in the cache: the "Covers" phase
/// resumes from where it was interrupted (loads by cache state, not by the
/// current scan's list); v3 entries do not store it — one re-sync is needed.
pub const CACHE_SCHEMA: u32 = 4;

/// Where to fetch a book's cover from — stored in the cache so that the
/// "Covers" phase (the 3rd SMB pass) can RESUME after a restart: we load the
/// cover of every book that still has no `cover_url` from this source (not from
/// the list gathered in the current scan). `None` — there is no cover or it is
/// already loaded / not needed.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum CoverSrc {
    /// No cover, or it is not from the network 3rd pass (a local book).
    #[default]
    None,
    /// Bare FB2: `<binary>` from the file tail by `cover_href`.
    Fb2Tail(String),
    /// EPUB: pointwise via the zip index (OPF → cover).
    EpubZip,
    /// `.fb2.zip`: the embedded fb2 is downloaded in full, cover by `cover_href`.
    Fb2ZipFull(String),
}

/// Scan progress for the status bar: which PHASE is running and its counter.
/// Phases are sequential, each has its own counter (covers come after the
/// metadata is ready and are slow over SMB — without a separate counter the bar
/// froze at "N/N" with a spinning indicator). The phase 2/3 counter counts
/// EVERY book, even one skipped by mtime+size — so at the end of both phases it
/// reads exactly "total/total".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScanProgress {
    /// Phase 1 "Walk": books found (the total is not yet known — the walk is in progress).
    Walk(usize),
    /// Phase 2 "Metadata": (checked, total).
    Meta(usize, usize),
    /// Phase 3 "Covers": (checked, total).
    Covers(usize, usize),
}

/// A book entry in the library (metadata + cover preview).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BookEntry {
    /// Absolute path to the book file.
    pub path: String,
    /// Title (or file name, if missing from the metadata).
    pub title: String,
    /// Authors joined by commas (empty if unknown).
    pub authors: String,
    /// Author's series from the metadata (`<sequence>`); empty — not in a series.
    #[serde(default)]
    pub series: String,
    /// Volume number within the series (`None` — no number / standalone book).
    #[serde(default)]
    pub series_num: Option<u32>,
    /// `data:` URL of the downscaled cover, if any.
    pub cover_url: Option<String>,
    /// Whether PDF-specific library enrichment has already been attempted.
    #[serde(default)]
    pub pdf_enriched: bool,
    /// Cover source for lazy loading in the "Covers" phase (SMB). While
    /// `cover_url` is empty and this is not `None`, the cover still needs to be
    /// loaded — that is how the phase resumes after a restart from cache state.
    /// See [`CoverSrc`].
    #[serde(default)]
    pub cover_src: CoverSrc,
    /// Relative path of the book's folder within the library (for folder mode).
    pub folder: String,
    /// File modification time (Unix seconds) — the cache invalidation key.
    pub mtime: u64,
    /// File size in bytes — the second invalidation key TOGETHER with mtime:
    /// a mismatch of mtime OR size → the file is re-read (P-011).
    #[serde(default)]
    pub size: u64,
    /// Unix time of the book's last open (0 — never opened);
    /// the sort key of the "Read" shelf (P-009).
    #[serde(default)]
    pub last_open: u64,
    /// Library identifier (groundwork for multiple libraries, P-009);
    /// 0 — the current (single) library.
    #[serde(default)]
    pub library_id: u32,
    /// Schema version with which the entry was created ([`CACHE_SCHEMA`]).
    /// Old entries without the field are read as 0 → `cache_get` rejects them
    /// and the scan recreates them with the full set of fields (series, cover).
    #[serde(default)]
    pub cache_v: u32,
}

/// Path to the library cache DB in the profile.
fn cache_path() -> Option<std::path::PathBuf> {
    Some(settings::profile_dir()?.join("library.redb"))
}

// All catalog readers/writers share redb's process-exclusive handle during point removal.
static DATABASE: OnceLock<Database> = OnceLock::new();
static DATABASE_OPEN: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn database() -> Result<&'static Database, String> {
    if let Some(db) = DATABASE.get() {
        return Ok(db);
    }
    let _opening = DATABASE_OPEN
        .lock()
        .map_err(|_| "Library opening lock poisoned".to_owned())?;
    if let Some(db) = DATABASE.get() {
        return Ok(db);
    }
    let path = cache_path().ok_or_else(|| "Library profile unavailable".to_owned())?;
    #[cfg(feature = "perf_metrics")]
    let started = std::time::Instant::now();
    let result = Database::create(path);
    #[cfg(feature = "perf_metrics")]
    crate::perf_metrics::record(crate::perf_metrics::Event::LibraryCatalogOpen {
        success: result.is_ok(),
        duration_us: started.elapsed().as_micros(),
    });
    let db = result.map_err(|error| error.to_string())?;
    DATABASE
        .set(db)
        .map_err(|_| "Library handle already initialized".to_owned())?;
    DATABASE
        .get()
        .ok_or_else(|| "Library handle unavailable".to_owned())
}

/// Whether `name` is a publisher marketing series (not the work's own series) to
/// ignore for volume numbering: e.g. Manticore's only `<sequence>` is this kind
/// and does not make a book a volume. The set is locale data, not a hardcoded
/// list — it comes from the `lib.publisher_series` translation (a '|'-separated,
/// lowercase list, empty for locales without such series), so each book
/// ecosystem ships its own.
fn is_publisher_series(name: &str) -> bool {
    let name = name.trim().to_lowercase();
    crate::i18n::tr("lib.publisher_series")
        .split('|')
        .map(str::trim)
        .any(|s| !s.is_empty() && s == name)
}

/// Series and volume number from the `<sequence>` metadata with publisher
/// series filtered out (see [`is_publisher_series`]): returns `("", None)` for
/// standalone books and books that list only a publisher series.
#[must_use]
pub fn series_of(seq: Option<&ebook_engine::dom::Sequence>) -> (String, Option<u32>) {
    match seq {
        Some(s) if !is_publisher_series(&s.name) => (s.name.clone(), s.number),
        _ => (String::new(), None),
    }
}

/// Fetch an entry from the cache if the file is unchanged — both `mtime` AND
/// `size` match — and the entry was created with the current schema version
/// ([`CACHE_SCHEMA`]). Otherwise `None`: the scan will re-read the file
/// (changed) or recreate the entry (schema is stale).
#[must_use]
pub fn cache_get(path: &str, mtime: u64, size: u64) -> Option<BookEntry> {
    let entry = cache_get_any(path)?;
    (entry.mtime == mtime && entry.size == size && entry.cache_v >= CACHE_SCHEMA).then_some(entry)
}

/// A cache entry without the `mtime` check — for carrying over
/// `last_open`/`library_id` when the scan recreates an entry (the file
/// changed, the open history did not).
#[must_use]
pub fn cache_get_any(path: &str) -> Option<BookEntry> {
    let db = database().ok()?;
    let read = db.begin_read().ok()?;
    let table = read.open_table(TABLE).ok()?;
    let value = table.get(path).ok()??;
    serde_json::from_str(value.value()).ok()
}

/// The whole book list from the cache (without walking the disk) — for instant display.
#[must_use]
pub fn cached_list(root: &str) -> Vec<BookEntry> {
    #[cfg(feature = "perf_metrics")]
    crate::perf_metrics::record(crate::perf_metrics::Event::LibraryCatalog {
        operation: "list_begin",
        rows: 0,
    });
    let Ok(db) = database() else {
        return Vec::new();
    };
    let Ok(read) = db.begin_read() else {
        return Vec::new();
    };
    let Ok(table) = read.open_table(TABLE) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    #[cfg(feature = "perf_metrics")]
    let mut visited = 0;
    if let Ok(iter) = table.iter() {
        for (_key, value) in iter.flatten() {
            #[cfg(feature = "perf_metrics")]
            {
                visited += 1;
            }
            if let Ok(mut entry) = serde_json::from_str::<BookEntry>(value.value()) {
                // Only books of the CURRENT root (the backend's root_key: the
                // folder path or the canonical smb URI): entries of other roots
                // are not shown; prune will clear them after the scan finishes.
                if !backend::path_under(root, &entry.path) {
                    continue;
                }
                // Subfolder — on the fly relative to the CURRENT root (as a
                // string: the entry path may be a virtual smb://…, P-011).
                entry.folder = entry
                    .path
                    .strip_prefix(root)
                    .and_then(|rest| {
                        let rest = rest.trim_start_matches('/');
                        rest.rsplit_once('/').map(|(dir, _file)| dir.to_owned())
                    })
                    .unwrap_or_default();
                out.push(entry);
            }
        }
    }
    #[cfg(feature = "perf_metrics")]
    crate::perf_metrics::record(crate::perf_metrics::Event::LibraryCatalog {
        operation: "list",
        rows: visited,
    });
    out
}

/// All books ever opened (`last_open > 0`), most recent first — the "Read"
/// shelf (P-009 T-004). WITHOUT a filter by the current root: a book is opened
/// from the library it resided in (the entry path is absolute). Identity:
/// entries are unique by path; identical books in different libraries are
/// distinct entries (different paths and `library_id`) and do not conflict.
#[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument)]
#[must_use]
pub fn cached_recent() -> Vec<BookEntry> {
    #[cfg(feature = "perf_metrics")]
    crate::perf_metrics::record(crate::perf_metrics::Event::LibraryCatalog {
        operation: "recent_begin",
        rows: 0,
    });
    let Ok(db) = database() else {
        return Vec::new();
    };
    let Ok(read) = db.begin_read() else {
        return Vec::new();
    };
    let Ok(table) = read.open_table(TABLE) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    #[cfg(feature = "perf_metrics")]
    let mut visited = 0;
    if let Ok(iter) = table.iter() {
        for (_key, value) in iter.flatten() {
            #[cfg(feature = "perf_metrics")]
            {
                visited += 1;
            }
            if let Ok(entry) = serde_json::from_str::<BookEntry>(value.value()) {
                if entry.last_open > 0 {
                    out.push(entry);
                }
            }
        }
    }
    out.sort_by(|a, b| {
        b.last_open
            .cmp(&a.last_open)
            .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
    });
    #[cfg(feature = "perf_metrics")]
    crate::perf_metrics::record(crate::perf_metrics::Event::LibraryCatalog {
        operation: "recent",
        rows: visited,
    });
    out
}

/// Remove from the cache the entries whose paths no longer exist on disk; the
/// cleanup is SCOPED to the scanned library's root (`root`) — entries of other
/// libraries (and their `last_open`) are untouched (P-010).
pub fn prune_cache(root: &str, keep: &std::collections::HashSet<String>) {
    let Ok(db) = database() else {
        return;
    };
    let stale: Vec<String> = {
        let Ok(read) = db.begin_read() else { return };
        let Ok(table) = read.open_table(TABLE) else {
            return;
        };
        let Ok(iter) = table.iter() else { return };
        iter.flatten()
            .map(|(key, _)| key.value().to_owned())
            .filter(|k| backend::path_under(root, k) && !keep.contains(k))
            .collect()
    };
    if stale.is_empty() {
        return;
    }
    let Ok(write) = db.begin_write() else { return };
    {
        let Ok(mut table) = write.open_table(TABLE) else {
            return;
        };
        for key in &stale {
            let _ = table.remove(key.as_str());
        }
    }
    let _ = write.commit();
}

/// Mark a book's open in its properties: `last_open` = now (P-009).
/// Updates ONLY an existing cache entry — a book outside the library
/// (opened as a file from elsewhere) does not spawn a ghost entry.
#[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument)]
pub fn touch_last_open(path: &str) {
    if backend::calibre::is_locator(path) {
        return;
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or_default();
    let Ok(db) = database() else {
        return;
    };
    let Ok(write) = db.begin_write() else { return };
    {
        let Ok(mut table) = write.open_table(TABLE) else {
            return;
        };
        let Some(mut entry) = table
            .get(path)
            .ok()
            .flatten()
            .and_then(|v| serde_json::from_str::<BookEntry>(v.value()).ok())
        else {
            return;
        };
        entry.last_open = now;
        let Ok(json) = serde_json::to_string(&entry) else {
            return;
        };
        let _ = table.insert(path, json.as_str());
    }
    let _ = write.commit();
}

/// Save a book entry to the cache.
pub fn cache_put(entry: &BookEntry) {
    let Ok(json) = serde_json::to_string(entry) else {
        return;
    };
    let Ok(db) = database() else {
        return;
    };
    let Ok(write) = db.begin_write() else { return };
    {
        let Ok(mut table) = write.open_table(TABLE) else {
            return;
        };
        let _ = table.insert(entry.path.as_str(), json.as_str());
    }
    let _ = write.commit();
}

/// Save PDF enrichment into an existing library cache entry.
///
/// Returns the updated entry so callers can update visible in-memory shelves.
#[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument)]
#[must_use]
pub fn cache_pdf_enrichment(
    path: &str,
    title: Option<&str>,
    author: Option<&str>,
    cover_url: Option<&str>,
) -> Option<BookEntry> {
    let mut entry = cache_get_any(path)?;
    entry.pdf_enriched = true;
    if let Some(title) = title.map(str::trim).filter(|value| !value.is_empty()) {
        title.clone_into(&mut entry.title);
    }
    if let Some(author) = author.map(str::trim).filter(|value| !value.is_empty()) {
        author.clone_into(&mut entry.authors);
    }
    if let Some(cover_url) = cover_url.map(str::trim).filter(|value| !value.is_empty()) {
        entry.cover_url = Some(cover_url.to_owned());
    }
    cache_put(&entry);
    Some(entry)
}

/// Has a full scan of the root already been performed? (see [`SYNCED`])
#[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument)]
#[must_use]
pub fn sync_done(root: &str) -> bool {
    let Ok(db) = database() else {
        return false;
    };
    let Ok(read) = db.begin_read() else {
        return false;
    };
    let Ok(table) = read.open_table(SYNCED) else {
        return false;
    };
    matches!(table.get(root), Ok(Some(_)))
}

/// Mark a root: a full scan has completed successfully.
#[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument)]
pub fn sync_mark(root: &str) {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or_default();
    let Ok(db) = database() else {
        return;
    };
    let Ok(write) = db.begin_write() else { return };
    {
        let Ok(mut table) = write.open_table(SYNCED) else {
            return;
        };
        let _ = table.insert(root, now);
    }
    let _ = write.commit();
}

/// The remembered library folder (empty — the root).
#[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument)]
#[must_use]
pub fn folder_pos(lib_id: u32) -> String {
    let Ok(db) = database() else {
        return String::new();
    };
    let Ok(read) = db.begin_read() else {
        return String::new();
    };
    let Ok(table) = read.open_table(FOLDER_POS) else {
        return String::new();
    };
    table
        .get(lib_id)
        .ok()
        .flatten()
        .map(|v| v.value().to_owned())
        .unwrap_or_default()
}

/// Remember the current library folder.
#[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument)]
pub fn folder_pos_set(lib_id: u32, folder: &str) {
    let Ok(db) = database() else {
        return;
    };
    let Ok(write) = db.begin_write() else { return };
    {
        let Ok(mut table) = write.open_table(FOLDER_POS) else {
            return;
        };
        let _ = table.insert(lib_id, folder);
    }
    let _ = write.commit();
}

/// Downscale the cover and encode it into a `data:` URL (JPEG, height up to ~300px).
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
#[must_use]
pub fn thumb_data_url(img: &ebook_engine::dom::Image) -> Option<String> {
    thumb_from_bytes(&img.data)
}

/// The same thumbnail, but from the raw image bytes (a cover fetched from the
/// FB2 tail or pointwise from the EPUB zip index during a streaming scan).
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
#[must_use]
pub fn thumb_from_bytes(bytes: &[u8]) -> Option<String> {
    let decoded = image::load_from_memory(bytes).ok()?;
    let thumb = decoded.thumbnail(220, 320);
    let mut buf = Vec::new();
    thumb
        .write_to(
            &mut std::io::Cursor::new(&mut buf),
            image::ImageFormat::Jpeg,
        )
        .ok()?;
    let b64 = base64::engine::general_purpose::STANDARD.encode(&buf);
    Some(format!("data:image/jpeg;base64,{b64}"))
}
