//! SMB backend `smb://host/share[/path]` (P-011): a remote library is
//! Always online, without a local mirror.
//!
//! Cache entry paths are virtual `smb://…/file.fb2` (`root_key` =
//! the canonical URI); book metadata is built by the network scan (T-002)
//! by downloading the file into memory on a cache miss; only ONE cache file
//! lives on disk — the last opened book (stale-while-revalidate).

use std::path::PathBuf;

use super::UriBackend;
use crate::i18n::tr;

mod browse;
pub mod cache;
mod cover;
pub mod delete;
mod open;
pub use browse::{list_dirs, list_shares, test_connection};
pub use cache::{cached_book, read_cached_book};
pub use open::{download, fetch_meta};
mod error;
mod net;
use error::{close_await, net_await, net_next, replace_with_reconnect, SmbNetError, MAX_STALLS};
use net::{connect, read_head, unix_secs};

/// A parsed SMB URI (without credentials: login/password live in [`crate::library::creds`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SmbLocation {
    /// Host (lowercase).
    pub host: String,
    /// Share name.
    pub share: String,
    /// Path within the share ('' — the root), without a leading '/'.
    pub path: String,
}

/// Parse `smb://host/share[/path]`. Login/password IN the URI are forbidden
/// (secrets live only in the OS store): `smb://user@host/...` → `None`.
#[must_use]
pub fn parse(uri: &str) -> Option<SmbLocation> {
    let rest = uri.strip_prefix("smb://")?;
    if rest.contains('@') {
        return None;
    }
    let mut parts = rest.splitn(3, '/');
    let host = parts.next()?.trim().to_lowercase();
    let share = parts.next()?.trim().to_owned();
    if host.is_empty() || share.is_empty() {
        return None;
    }
    let path = parts
        .next()
        .map(|p| p.trim_matches('/').to_owned())
        .unwrap_or_default();
    Some(SmbLocation { host, share, path })
}

/// Canonical URI from a parsed one (lowercase host, no trailing '/').
#[must_use]
pub fn canonical_uri(loc: &SmbLocation) -> String {
    if loc.path.is_empty() {
        format!("smb://{}/{}", loc.host, loc.share)
    } else {
        format!("smb://{}/{}/{}", loc.host, loc.share, loc.path)
    }
}

/// Backend of the `smb` scheme.
pub struct SmbBackend;

impl UriBackend for SmbBackend {
    fn scheme(&self) -> &'static str {
        "smb"
    }

    fn display_name(&self, uri: &str) -> String {
        parse(uri).map_or_else(
            || uri.to_owned(),
            |l| {
                l.path
                    .rsplit('/')
                    .next()
                    .filter(|s| !s.is_empty())
                    .unwrap_or(&l.share)
                    .to_owned()
            },
        )
    }

    fn root_key(&self, uri: &str) -> Option<String> {
        parse(uri).map(|l| canonical_uri(&l))
    }

    // Network libraries do NOT have a local root: the scan is network-based
    // (T-002), there is no mirroring.
    fn to_local_path(&self, _uri: &str) -> Option<PathBuf> {
        None
    }
}

// ─── Network part (T-002): online scan and file access ───

use std::collections::HashSet;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use futures_util::StreamExt as _;
use smb::{Client, ClientConfig, ConnectionConfig, FileAccessMask, FileCreateArgs, UncPath};
use tokio::sync::mpsc::UnboundedSender;

use crate::library::creds::SmbCreds;
use crate::library::BookEntry;

type SmbFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// SMB client config shared by all connections.
///
/// `allow_unsigned_guest_access` lets anonymous/guest shares on hosts that
/// require message signing (e.g. Samba) connect: a guest/null session cannot
/// produce valid signatures, so the server replies with unsigned messages and
/// the default config rejects them ("signing is required for the session").
/// This relaxes signing ONLY for actual guest/null sessions — authenticated
/// sessions still require it (the `smb` crate gates it on the negotiated
/// session flags).
fn client_config() -> ClientConfig {
    ClientConfig {
        connection: ConnectionConfig {
            allow_unsigned_guest_access: true,
            timeout: Some(error::NET_TIMEOUT),
            ..ConnectionConfig::default()
        },
        ..ClientConfig::default()
    }
}

/// How much of the file head to fetch for FB2 metadata: `<description>` almost
/// always fits within the first few hundred KB (with a margin for large annotations).
const HEAD_BYTES: u64 = 256 * 1024;

/// The FB2 tail for the cover (`<binary>` at the end): in real books with a
/// large body it is almost always here; for those where it is deeper — a
/// placeholder remains.
const FB2_TAIL_BYTES: u64 = 1024 * 1024;

/// The EPUB tail for the ZIP End-Of-Central-Directory + the index itself (its
/// size is usually a few KB; we read with a margin).
const EPUB_TAIL_BYTES: u64 = 96 * 1024;

/// A cache miss — a book whose metadata/cover needs to be fetched.
struct Miss {
    /// The entry's virtual path (the card/cache key).
    virt: String,
    /// The file path within the share for downloading.
    rel: String,
    /// File size (for reading the tail/range for the cover).
    size: u64,
    mtime: u64,
}

use crate::library::CoverSrc;

/// The book title from the file name (without the extension) — a fallback when
/// there is no metadata (FB2 not yet fetched / a non-FB2 format).
fn name_title(in_lib: &str) -> String {
    in_lib
        .rsplit('/')
        .next()
        .and_then(|n| n.rsplit_once('.').map(|(s, _)| s.to_owned()))
        .unwrap_or_else(|| tr("common.untitled"))
}

/// A "light" book card from the file name — shown INSTANTLY, without
/// downloading; the author/cover are fetched by the second phase of
/// [`scan_smb`] and update the card.
fn light_entry(virt: &str, in_lib: &str, size: u64, mtime: u64, lib_id: u32) -> BookEntry {
    BookEntry {
        path: virt.to_owned(),
        title: name_title(in_lib),
        authors: String::new(),
        series: String::new(),
        series_num: None,
        cover_url: None,
        pdf_enriched: false,
        cover_src: CoverSrc::None, // filled in when metadata is fetched (phase 2)
        folder: in_lib
            .rsplit_once('/')
            .map(|(d, _)| d.to_owned())
            .unwrap_or_default(),
        mtime,
        size,
        last_open: crate::library::cache_get_any(virt).map_or(0, |p| p.last_open),
        library_id: lib_id,
        cache_v: crate::library::CACHE_SCHEMA,
    }
}

/// Fetch the metadata of a single cache miss (phase 2 of [`scan_smb`]): for FB2
/// — title/author/series from the file HEAD, other formats keep the file name.
/// We do NOT fetch the cover here — its source is stored in the entry's
/// `cover_src` so that the "Covers" phase fetches it (and resumes this after a
/// restart from cache state).
async fn resolve_miss(
    client: &Client,
    unc: &UncPath,
    root: &str,
    m: &Miss,
    lib_id: u32,
) -> Result<BookEntry, SmbNetError> {
    let in_lib = m
        .virt
        .strip_prefix(root)
        .map_or("", |s| s.trim_start_matches('/'));
    let ext = std::path::Path::new(in_lib)
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    let is_fb2 = ext.as_deref() == Some("fb2");
    // Metadata WITHOUT a full read: bare fb2 — from the head; zip containers
    // (.fb2.zip/epub/fb3) — via the zip index (the embedded fb2's head / OPF).
    let meta = if is_fb2 {
        match read_head(client, unc, &m.rel, HEAD_BYTES).await {
            Ok(head) => ebook_engine::book::head_meta(&head, ebook_engine::book::Format::Fb2),
            Err(SmbNetError::ConnLost(msg)) => return Err(SmbNetError::ConnLost(msg)),
            Err(SmbNetError::Other(_)) => None,
        }
    } else if matches!(ext.as_deref(), Some("zip" | "epub" | "fb3")) {
        match cover::zip_meta(client, unc, &m.rel, m.size).await {
            Ok(meta) => meta,
            Err(SmbNetError::ConnLost(msg)) => return Err(SmbNetError::ConnLost(msg)),
            Err(SmbNetError::Other(_)) => None,
        }
    } else {
        None
    };
    let title = meta
        .as_ref()
        .and_then(|me| me.title.clone())
        .unwrap_or_else(|| name_title(in_lib));
    let authors = meta.as_ref().map_or_else(String::new, |me| {
        me.authors
            .iter()
            .map(ebook_engine::dom::Author::display_name)
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(", ")
    });
    let (series, series_num) =
        crate::library::series_of(meta.as_ref().and_then(|me| me.sequence.as_ref()));
    // We pick the cover by format: bare fb2 — from the tail; epub — pointwise;
    // .fb2.zip/fb3 — by downloading the embedded fb2 in full (a deflate stream
    // cannot be read from the end), only if a cover_href was found in the head.
    let href = meta.as_ref().and_then(|me| me.cover_href.clone());
    let cover_src = match ext.as_deref() {
        Some("fb2") => href.map_or(CoverSrc::None, CoverSrc::Fb2Tail),
        Some("epub") => CoverSrc::EpubZip,
        Some("zip" | "fb3") => href.map_or(CoverSrc::None, CoverSrc::Fb2ZipFull),
        _ => CoverSrc::None,
    };
    Ok(BookEntry {
        path: m.virt.clone(),
        title,
        authors,
        series,
        series_num,
        cover_url: None, // the cover is loaded by the "Covers" phase via cover_src (see below)
        pdf_enriched: false,
        cover_src,
        folder: in_lib
            .rsplit_once('/')
            .map(|(d, _)| d.to_owned())
            .unwrap_or_default(),
        mtime: m.mtime,
        size: m.size,
        last_open: crate::library::cache_get_any(&m.virt).map_or(0, |p| p.last_open),
        library_id: lib_id,
        cache_v: crate::library::CACHE_SCHEMA,
    })
}

enum WalkOutcome {
    Done {
        found: HashSet<String>,
        items: Vec<Miss>,
    },
    Closed {
        found: HashSet<String>,
    },
}

async fn walk_once(
    client: &Client,
    unc: &UncPath,
    loc: &SmbLocation,
    root: &str,
    lib_id: u32,
    tx: &UnboundedSender<BookEntry>,
    progress: &UnboundedSender<crate::library::ScanProgress>,
) -> Result<WalkOutcome, SmbNetError> {
    let mut found = HashSet::new();
    let mut items: Vec<Miss> = Vec::new();
    let mut dirs = vec![loc.path.clone()];
    while let Some(dir) = dirs.pop() {
        let args =
            FileCreateArgs::make_open_existing(FileAccessMask::new().with_generic_read(true));
        let res = net_await(client.create_file(&unc.clone().with_path(&dir), &args)).await?;
        let handle = Arc::new(res.unwrap_dir());
        let mut stream = net_await(smb::resource::Directory::query::<
            smb::FileDirectoryInformation,
        >(&handle, "*"))
        .await?;
        while let Some(e) = net_next(stream.next()).await? {
            let name = e.file_name.to_string();
            if name == "." || name == ".." {
                continue;
            }
            let rel = if dir.is_empty() {
                name.clone()
            } else {
                format!("{dir}/{name}")
            };
            if e.file_attributes.directory() {
                dirs.push(rel);
                continue;
            }
            if !crate::library::scan::is_book_name(&name) {
                continue;
            }
            let in_lib = rel
                .strip_prefix(loc.path.as_str())
                .map_or(rel.as_str(), |s| s.trim_start_matches('/'))
                .to_owned();
            let virt = format!("{root}/{in_lib}");
            let mtime = unix_secs(e.last_write_time);
            let size = e.end_of_file;
            found.insert(virt.clone());
            let shown = crate::library::cache_get(&virt, mtime, size)
                .unwrap_or_else(|| light_entry(&virt, &in_lib, size, mtime, lib_id));
            if tx.send(shown).is_err() {
                return Ok(WalkOutcome::Closed { found });
            }
            items.push(Miss {
                virt,
                rel,
                size,
                mtime,
            });
            let _ = progress.send(crate::library::ScanProgress::Walk(items.len()));
        }
    }
    Ok(WalkOutcome::Done { found, items })
}

/// Network scan of an smb library (P-011 T-008): LAZY, streaming, in 3 passes
/// WITHOUT downloading whole books.
///
/// Phase 1 — tree walk: every book found goes to `tx` IMMEDIATELY (a cache hit
/// with ready metadata; a miss — a "light" card by file name), the list fills
/// in as the walk proceeds, not after a full listing. Phase 2 "Metadata" —
/// passes over ALL found books (a cache hit by mtime+size is skipped instantly,
/// a miss fetches the head — title/author/series). Phase 3 "Covers" — passes
/// over ALL books again (FB2 from the tail, EPUB pointwise, `.fb2.zip` in full),
/// fetching only the misses. Files are NOT written to disk; `progress` reports
/// the phase and its counter (phases 2/3 count every book — at the end exactly
/// "total/total").
pub fn scan_smb<'a>(
    uri: &'a str,
    creds: &'a SmbCreds,
    lib_id: u32,
    tx: &'a UnboundedSender<BookEntry>,
    progress: &'a UnboundedSender<crate::library::ScanProgress>,
) -> SmbFuture<'a, Result<HashSet<String>, String>> {
    Box::pin(scan_smb_inner(uri, creds, lib_id, tx, progress))
}

#[allow(
    clippy::too_many_lines,
    reason = "linear 3-phase scan pipeline (walk/metadata/covers) with inline reconnect+resume"
)]
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip(creds, tx))
)]
async fn scan_smb_inner(
    uri: &str,
    creds: &SmbCreds,
    lib_id: u32,
    tx: &UnboundedSender<BookEntry>,
    progress: &UnboundedSender<crate::library::ScanProgress>,
) -> Result<HashSet<String>, String> {
    let loc = parse(uri).ok_or("invalid smb URI")?;
    let root = canonical_uri(&loc);
    #[cfg(all(debug_assertions, feature = "trace_logs"))]
    tracing::debug!(%uri, base = %loc.path, "smb scan started");
    let (mut client, mut unc) = Box::pin(connect(&loc, creds))
        .await
        .map_err(SmbNetError::into_string)?;

    // ── PHASE 1 "Walk": list the tree, show books instantly, collect the list ──
    // `stalls` counts CONSECUTIVE reconnects that made no progress (reset on every
    // walk completion / item advance). With the per-break retry cap inside
    // reconnect_backoff, this bounds a flapping network (reconnect keeps succeeding
    // but the next op keeps timing out) so the scan can never spin forever.
    let mut stalls = 0u32;
    let (found, items) = loop {
        match walk_once(&client, &unc, &loc, &root, lib_id, tx, progress).await {
            Ok(WalkOutcome::Done { found, items }) => break (found, items),
            Ok(WalkOutcome::Closed { found }) => return Ok(found),
            Err(SmbNetError::ConnLost(_)) => {
                Box::pin(replace_with_reconnect(&mut client, &mut unc, &loc, creds))
                    .await
                    .map_err(SmbNetError::into_string)?;
                stalls += 1;
                if stalls >= MAX_STALLS {
                    return Err("smb: repeated connection loss during walk".to_owned());
                }
            }
            Err(error) => return Err(error.into_string()),
        }
    };
    stalls = 0; // the walk completed — progress made
    let total = items.len();
    #[cfg(all(debug_assertions, feature = "trace_logs"))]
    tracing::debug!(books = total, "smb walk finished, checking metadata");

    // ── PHASE 2 "Metadata": pass over ALL books (skip hits, read misses) ──
    // resolve_miss stores the cover source in the entry's cover_src — phase 3 loads by it.
    let mut i = 0;
    while i < total {
        let m = &items[i];
        if crate::library::cache_get(&m.virt, m.mtime, m.size).is_none() {
            let entry = match resolve_miss(&client, &unc, &root, m, lib_id).await {
                Ok(entry) => entry,
                Err(SmbNetError::ConnLost(_)) => {
                    Box::pin(replace_with_reconnect(&mut client, &mut unc, &loc, creds))
                        .await
                        .map_err(SmbNetError::into_string)?;
                    stalls += 1;
                    if stalls >= MAX_STALLS {
                        return Err("smb: repeated connection loss during metadata".to_owned());
                    }
                    continue;
                }
                Err(error) => return Err(error.into_string()),
            };
            crate::library::cache_put(&entry);
            if tx.send(entry).is_err() {
                return Ok(found);
            }
        }
        let _ = progress.send(crate::library::ScanProgress::Meta(i + 1, total));
        stalls = 0; // an item advanced — progress made
        i += 1;
    }

    // ── PHASE 3 "Covers": pass over ALL books; fetch those that still have NO
    // cover_url, by the saved cover_src. The "whether to load" decision is taken
    // from the CACHE, not from the current scan's list — so the phase RESUMES
    // after a restart: already loaded covers are skipped (cover_url is present),
    // the unfinished ones are caught up. ──
    #[cfg(all(debug_assertions, feature = "trace_logs"))]
    tracing::debug!(books = total, "smb metadata ready, fetching missing covers");
    let mut i = 0;
    while i < total {
        let m = &items[i];
        if let Some(mut entry) = crate::library::cache_get(&m.virt, m.mtime, m.size) {
            if entry.cover_url.is_none() {
                let raw = match entry.cover_src.clone() {
                    CoverSrc::Fb2Tail(href) => {
                        cover::fb2_cover(&client, &unc, &m.rel, m.size, &href).await
                    }
                    CoverSrc::EpubZip => cover::epub_cover(&client, &unc, &m.rel, m.size).await,
                    CoverSrc::Fb2ZipFull(href) => {
                        cover::fb2zip_cover(&client, &unc, &m.rel, m.size, &href).await
                    }
                    CoverSrc::None => Ok(None),
                };
                let raw = match raw {
                    Ok(raw) => raw,
                    Err(SmbNetError::ConnLost(_)) => {
                        Box::pin(replace_with_reconnect(&mut client, &mut unc, &loc, creds))
                            .await
                            .map_err(SmbNetError::into_string)?;
                        stalls += 1;
                        if stalls >= MAX_STALLS {
                            return Err("smb: repeated connection loss during covers".to_owned());
                        }
                        continue;
                    }
                    Err(SmbNetError::Other(_)) => None,
                };
                if let Some(url) = raw.as_deref().and_then(crate::library::thumb_from_bytes) {
                    entry.cover_url = Some(url);
                    crate::library::cache_put(&entry);
                    if tx.send(entry).is_err() {
                        return Ok(found);
                    }
                }
            }
        }
        let _ = progress.send(crate::library::ScanProgress::Covers(i + 1, total));
        stalls = 0; // an item advanced — progress made
        i += 1;
    }
    close_await(client.close()).await;
    Ok(found)
}
