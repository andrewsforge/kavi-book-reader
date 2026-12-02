//! Lazy extraction of a LOCAL book's metadata and cover without reading the
//! whole file — the same approach as the SMB scan (product requirement:
//! uniform behaviour for the network and local libraries).
//!
//! Bare FB2 — the head (`<description>`) and the tail (the `<binary>` cover);
//! zip containers (`.fb2.zip`/EPUB) — via the central directory: EPUB metadata
//! from the OPF and the cover by offset, for `.fb2.zip` the metadata from the
//! embedded fb2's head. The `.fb2.zip` cover (unlike SMB) is extracted on the
//! local disk: extracting the embedded fb2 in full is cheap here, and the shelf
//! needs an image, as before.

use std::fs::File;
use std::io::{Read as _, Seek as _, SeekFrom};
use std::path::Path;

use ebook_engine::book::{self, Format};
use ebook_engine::dom::Metadata;
use ebook_engine::formats::{epub, zip_index};

/// How much of a bare fb2's head to read for metadata.
const HEAD: u64 = 256 * 1024;
/// The tail for the fb2 cover / zip index.
const TAIL: u64 = 1024 * 1024;
/// Margin for the local zip header during pointwise reading of an entry.
const LOCAL_PAD: u64 = 4096;

/// Read `len` bytes from offset `off` (or fewer at EOF).
fn read_at(f: &mut File, off: u64, len: u64) -> Option<Vec<u8>> {
    f.seek(SeekFrom::Start(off)).ok()?;
    let mut buf = Vec::new();
    f.take(len).read_to_end(&mut buf).ok()?;
    Some(buf)
}

/// File extension in lowercase.
fn ext_of(path: &Path) -> Option<String> {
    path.extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
}

/// A file name inside the zip has the extension `ext` (case-insensitive).
fn has_ext(name: &str, ext: &str) -> bool {
    Path::new(name)
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(ext))
}

/// Book metadata without a full read of the file. `None` — a format without a
/// lazy path (txt/md or could not be parsed): the caller will keep the file name.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
#[must_use]
pub fn meta(path: &Path) -> Option<Metadata> {
    let ext = ext_of(path)?;
    let mut f = File::open(path).ok()?;
    if ext == "fb2" {
        let head = read_at(&mut f, 0, HEAD)?;
        return book::head_meta(&head, Format::Fb2);
    }
    if matches!(ext.as_str(), "zip" | "epub" | "fb3") {
        let size = f.metadata().ok()?.len();
        let entries = central_dir(&mut f, size)?;
        // EPUB: metadata in the OPF.
        if let Some(opf) = entries.iter().find(|e| has_ext(&e.name, "opf")) {
            let raw = read_at(&mut f, opf.local_offset, opf.comp_size + LOCAL_PAD)?;
            let xml = zip_index::inflate_entry(&raw, opf)?;
            return epub::meta_from_opf(&String::from_utf8_lossy(&xml));
        }
        // FB2.zip: the embedded fb2's head.
        let fb2 = entries.iter().find(|e| has_ext(&e.name, "fb2"))?;
        let raw = read_at(
            &mut f,
            fb2.local_offset,
            30 + fb2.name.len() as u64 + 64 + HEAD,
        )?;
        let head = zip_index::inflate_entry_prefix(
            &raw,
            fb2.method,
            usize::try_from(HEAD * 2).unwrap_or(512 * 1024),
        )?;
        return book::head_meta(&head, Format::Fb2);
    }
    None
}

/// A book's cover without a full read: bare fb2 — from the tail by `cover_href`;
/// EPUB — pointwise from the zip. For `.fb2.zip` the cover is at the end of the
/// embedded fb2 — we do not fetch it here (it appears when the book is opened).
/// `None` — there is no cover / it is expensive.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
#[must_use]
pub fn cover(path: &Path, meta: Option<&Metadata>) -> Option<Vec<u8>> {
    let ext = ext_of(path)?;
    let mut f = File::open(path).ok()?;
    let size = f.metadata().ok()?.len();
    if ext == "fb2" {
        let href = meta?.cover_href.as_deref()?;
        let want = TAIL.min(size);
        let tail = read_at(&mut f, size - want, want)?;
        if let Some(img) = book::cover_from_tail(&tail, href, Format::Fb2) {
            return Some(img.data);
        }
        // The cover is not in the tail: in illustrated fb2 the `<binary>`s are
        // scattered across the file and the cover may be at the start/middle. On
        // the local disk (unlike the network) we read the whole file — a rare,
        // fast path.
        if want < size {
            let whole = read_at(&mut f, 0, size)?;
            return book::cover_from_tail(&whole, href, Format::Fb2).map(|img| img.data);
        }
        return None;
    }
    if ext == "epub" {
        let entries = central_dir(&mut f, size)?;
        let opf_name = entries
            .iter()
            .find(|e| has_ext(&e.name, "opf"))
            .map(|e| e.name.clone())?;
        let opf = entries.iter().find(|e| e.name == opf_name)?;
        let opf_raw = read_at(&mut f, opf.local_offset, opf.comp_size + LOCAL_PAD)?;
        let opf_xml = zip_index::inflate_entry(&opf_raw, opf)?;
        let opf_dir = opf_name.rsplit_once('/').map_or("", |(d, _)| d);
        let cover_name = epub::cover_path_from_opf(&String::from_utf8_lossy(&opf_xml), opf_dir)?;
        let cov = entries.iter().find(|e| e.name == cover_name)?;
        let cov_raw = read_at(&mut f, cov.local_offset, cov.comp_size + LOCAL_PAD)?;
        return zip_index::inflate_entry(&cov_raw, cov);
    }
    if matches!(ext.as_str(), "zip" | "fb3") {
        // .fb2.zip: the cover is among the embedded fb2's `<binary>`s (often at
        // its end). Fetching this over the network is expensive (SMB does not
        // extract the .fb2.zip cover), but on the local disk extracting the
        // embedded fb2 in full is cheap — we extract it so the shelf has a
        // cover, as with a full read before.
        let href = meta?.cover_href.as_deref()?;
        let entries = central_dir(&mut f, size)?;
        let fb2 = entries.iter().find(|e| has_ext(&e.name, "fb2"))?;
        let raw = read_at(
            &mut f,
            fb2.local_offset,
            fb2.comp_size + LOCAL_PAD + 30 + fb2.name.len() as u64,
        )?;
        let inner = zip_index::inflate_entry(&raw, fb2)?;
        return book::cover_from_tail(&inner, href, Format::Fb2).map(|img| img.data);
    }
    None
}

/// The zip archive's central directory from the file tail (+ a pointwise extra read of the index).
fn central_dir(f: &mut File, size: u64) -> Option<Vec<zip_index::ZipEntry>> {
    let want = TAIL.min(size);
    let tail = read_at(f, size - want, want)?;
    let (cd_off, cd_size) = zip_index::find_eocd(&tail)?;
    let tail_start = size - tail.len() as u64;
    let cd = if cd_off >= tail_start {
        let from = usize::try_from(cd_off - tail_start).ok()?;
        tail.get(from..from + usize::try_from(cd_size).ok()?)?
            .to_vec()
    } else {
        read_at(f, cd_off, cd_size)?
    };
    Some(zip_index::parse_central_dir(&cd))
}
