//! Fetching a book's cover during a streaming scan WITHOUT downloading the
//! whole file (the 3rd pass of [`super::scan_smb`]).
//!
//! - FB2 — a monolithic XML without an index: the `<binary>` cover is found by
//!   a text search in the file TAIL (in real books it is at the end, after the body).
//! - EPUB — a ZIP with an index: the central directory locates the OPF and the
//!   cover file itself, which is read POINTWISE by offset and inflated.
//! - `.fb2.zip` — the embedded fb2 is compressed as a SINGLE deflate stream,
//!   and the cover is at its end; it cannot be fetched pointwise (deflate is
//!   sequential), so we fetch the embedded fb2 in full. Expensive (≈the whole
//!   file) — only in the background pass.

use smb::{Client, UncPath};

use super::net::{read_range, read_tail};
use super::{SmbNetError, EPUB_TAIL_BYTES, FB2_TAIL_BYTES};

/// Margin for the local zip header (30 bytes + name + extra) during pointwise
/// reading of an entry: we read `comp_size + LOCAL_PAD` to cover the header.
const LOCAL_PAD: u64 = 4096;

/// FB2 cover from the file tail (see the module comment). `cover_href` is
/// `Metadata.cover_href` from [`ebook_engine::book::head_meta`] (`#id`).
pub async fn fb2_cover(
    client: &Client,
    unc: &UncPath,
    rel: &str,
    size: u64,
    cover_href: &str,
) -> Result<Option<Vec<u8>>, SmbNetError> {
    let tail = read_tail(client, unc, rel, size, FB2_TAIL_BYTES).await?;
    Ok(
        ebook_engine::book::cover_from_tail(&tail, cover_href, ebook_engine::book::Format::Fb2)
            .map(|img| img.data),
    )
}

/// EPUB cover pointwise via the zip index (see the module comment).
pub async fn epub_cover(
    client: &Client,
    unc: &UncPath,
    rel: &str,
    size: u64,
) -> Result<Option<Vec<u8>>, SmbNetError> {
    use ebook_engine::formats::zip_index;

    // 1. Tail → End-Of-Central-Directory → the index's position and size.
    let tail = read_tail(client, unc, rel, size, EPUB_TAIL_BYTES).await?;
    let Some((cd_off, cd_size)) = zip_index::find_eocd(&tail) else {
        return Ok(None);
    };
    let tail_start = size - tail.len() as u64;

    // 2. Central Directory: from the already read tail or by a pointwise extra read.
    let cd = if cd_off >= tail_start {
        let Some(from) = usize::try_from(cd_off - tail_start).ok() else {
            return Ok(None);
        };
        let Some(len) = usize::try_from(cd_size).ok() else {
            return Ok(None);
        };
        let Some(bytes) = tail.get(from..from + len) else {
            return Ok(None);
        };
        bytes.to_vec()
    } else {
        read_range(client, unc, rel, cd_off, cd_size).await?
    };
    let entries = zip_index::parse_central_dir(&cd);

    // 3. OPF package (preferably via META-INF/container.xml, otherwise via .opf).
    let Some(opf_name) = opf_path(client, unc, rel, &entries).await? else {
        return Ok(None);
    };
    let Some(opf_entry) = entries.iter().find(|e| e.name == opf_name) else {
        return Ok(None);
    };
    let opf_raw = read_range(
        client,
        unc,
        rel,
        opf_entry.local_offset,
        opf_entry.comp_size + LOCAL_PAD,
    )
    .await?;
    let Some(opf_xml_bytes) = zip_index::inflate_entry(&opf_raw, opf_entry) else {
        return Ok(None);
    };
    let opf_xml = String::from_utf8_lossy(&opf_xml_bytes);
    let opf_dir = opf_name.rsplit_once('/').map_or("", |(d, _)| d);
    let Some(cover_name) = ebook_engine::formats::epub::cover_path_from_opf(&opf_xml, opf_dir)
    else {
        return Ok(None);
    };

    // 4. The cover file itself — pointwise by offset.
    let Some(cov) = entries.iter().find(|e| e.name == cover_name) else {
        return Ok(None);
    };
    let cov_raw = read_range(
        client,
        unc,
        rel,
        cov.local_offset,
        cov.comp_size + LOCAL_PAD,
    )
    .await?;
    Ok(zip_index::inflate_entry(&cov_raw, cov))
}

/// `.fb2.zip` cover over SMB — the embedded fb2 is compressed as a single
/// deflate stream, and its `<binary>` cover is at the end: it cannot be fetched
/// pointwise (deflate is sequential), so we download the embedded fb2 IN FULL
/// and take the image by `cover_href`. Expensive (≈the whole file over the
/// network) — hence only in the background 3rd scan pass.
pub async fn fb2zip_cover(
    client: &Client,
    unc: &UncPath,
    rel: &str,
    size: u64,
    cover_href: &str,
) -> Result<Option<Vec<u8>>, SmbNetError> {
    use ebook_engine::formats::zip_index;
    let Some(entries) = read_central_dir(client, unc, rel, size).await? else {
        return Ok(None);
    };
    let Some(fb2) = entries.iter().find(|e| {
        std::path::Path::new(&e.name)
            .extension()
            .is_some_and(|x| x.eq_ignore_ascii_case("fb2"))
    }) else {
        return Ok(None);
    };
    let want = 30 + fb2.name.len() as u64 + 64 + fb2.comp_size + LOCAL_PAD;
    let raw = read_range(client, unc, rel, fb2.local_offset, want).await?;
    let Some(inner) = zip_index::inflate_entry(&raw, fb2) else {
        return Ok(None);
    };
    Ok(
        ebook_engine::book::cover_from_tail(&inner, cover_href, ebook_engine::book::Format::Fb2)
            .map(|img| img.data),
    )
}

/// Metadata of a book in a zip container (`.fb2.zip`/EPUB) WITHOUT extracting
/// the whole file: via the central directory we find the embedded document and
/// read only its beginning (FB2 — the `<description>` head; EPUB — the OPF
/// package). No downloading of the whole book — a single lazy path for SMB and
/// the local library.
pub async fn zip_meta(
    client: &Client,
    unc: &UncPath,
    rel: &str,
    size: u64,
) -> Result<Option<ebook_engine::dom::Metadata>, SmbNetError> {
    use ebook_engine::formats::zip_index;

    let Some(entries) = read_central_dir(client, unc, rel, size).await? else {
        return Ok(None);
    };

    // EPUB: the metadata (title/author/series) lives in the OPF package.
    if let Some(opf_name) = opf_path(client, unc, rel, &entries).await? {
        if let Some(opf) = entries.iter().find(|e| e.name == opf_name) {
            let raw = read_range(
                client,
                unc,
                rel,
                opf.local_offset,
                opf.comp_size + LOCAL_PAD,
            )
            .await?;
            let Some(xml) = zip_index::inflate_entry(&raw, opf) else {
                return Ok(None);
            };
            return Ok(ebook_engine::formats::epub::meta_from_opf(
                &String::from_utf8_lossy(&xml),
            ));
        }
    }

    // FB2.zip: the embedded `.fb2` → read only the beginning (the head) → head_meta.
    let Some(fb2) = entries.iter().find(|e| {
        std::path::Path::new(&e.name)
            .extension()
            .is_some_and(|x| x.eq_ignore_ascii_case("fb2"))
    }) else {
        return Ok(None);
    };
    let want = 30 + fb2.name.len() as u64 + 64 + FB2_HEAD_COMPRESSED;
    let raw = read_range(client, unc, rel, fb2.local_offset, want).await?;
    let Some(head) = zip_index::inflate_entry_prefix(&raw, fb2.method, FB2_HEAD_DECOMPRESSED)
    else {
        return Ok(None);
    };
    Ok(ebook_engine::book::head_meta(
        &head,
        ebook_engine::book::Format::Fb2,
    ))
}

/// The zip archive's central directory via the tail (+ a pointwise extra read
/// if the index did not fit into the tail).
async fn read_central_dir(
    client: &Client,
    unc: &UncPath,
    rel: &str,
    size: u64,
) -> Result<Option<Vec<ebook_engine::formats::zip_index::ZipEntry>>, SmbNetError> {
    use ebook_engine::formats::zip_index;
    let tail = read_tail(client, unc, rel, size, EPUB_TAIL_BYTES).await?;
    let Some((cd_off, cd_size)) = zip_index::find_eocd(&tail) else {
        return Ok(None);
    };
    let tail_start = size - tail.len() as u64;
    let cd = if cd_off >= tail_start {
        let Some(from) = usize::try_from(cd_off - tail_start).ok() else {
            return Ok(None);
        };
        let Some(len) = usize::try_from(cd_size).ok() else {
            return Ok(None);
        };
        let Some(bytes) = tail.get(from..from + len) else {
            return Ok(None);
        };
        bytes.to_vec()
    } else {
        read_range(client, unc, rel, cd_off, cd_size).await?
    };
    Ok(Some(zip_index::parse_central_dir(&cd)))
}

/// How many COMPRESSED bytes of the embedded fb2 to fetch for the head (`<description>`).
const FB2_HEAD_COMPRESSED: u64 = 128 * 1024;
/// Up to how many DECOMPRESSED bytes to inflate (description is at the document start).
const FB2_HEAD_DECOMPRESSED: usize = 512 * 1024;

/// The OPF package path: we read `META-INF/container.xml` (it is tiny and at
/// the start of the archive); if that fails — we take the first `.opf` from the index.
async fn opf_path(
    client: &Client,
    unc: &UncPath,
    rel: &str,
    entries: &[ebook_engine::formats::zip_index::ZipEntry],
) -> Result<Option<String>, SmbNetError> {
    use ebook_engine::formats::zip_index;
    if let Some(cont) = entries.iter().find(|e| e.name == "META-INF/container.xml") {
        let raw = read_range(
            client,
            unc,
            rel,
            cont.local_offset,
            cont.comp_size + LOCAL_PAD,
        )
        .await?;
        if let Some(xml) = zip_index::inflate_entry(&raw, cont) {
            let xml = String::from_utf8_lossy(&xml);
            if let Ok(Some(p)) = ebook_engine::formats::epub::find_opf_path(&xml) {
                return Ok(Some(p));
            }
        }
    }
    Ok(entries
        .iter()
        .find(|e| {
            std::path::Path::new(&e.name)
                .extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("opf"))
        })
        .map(|e| e.name.clone()))
}
