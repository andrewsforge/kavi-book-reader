//! Partial reading of a ZIP container via the central directory.
//!
//! EPUB/FB3 are ZIP archives whose end holds an INDEX (the End Of Central
//! Directory and the Central Directory) with the offsets and sizes of all
//! embedded files. This allows pulling out a single file (the cover) precisely
//! by offset, without unpacking the whole archive — for a streaming scan of
//! network libraries, where fetching the entire book just for an image is too
//! expensive.
//!
//! A minimal subset of the ZIP format is implemented (no ZIP64, no encryption):
//! enough for EPUB covers. Compression methods are `stored` (0) and `deflate` (8).

use std::io::Read as _;

/// A central-directory entry: the path inside the archive and where the raw data is.
pub struct ZipEntry {
    /// File name inside the archive (`OEBPS/cover.jpg`).
    pub name: String,
    /// Compression method: 0 — `stored`, 8 — `deflate`.
    pub method: u16,
    /// Offset of the file's local header from the start of the archive.
    pub local_offset: u64,
    /// Size of the compressed data.
    pub comp_size: u64,
}

/// End Of Central Directory signature.
const EOCD_SIG: [u8; 4] = [0x50, 0x4b, 0x05, 0x06];
/// Central Directory entry signature.
const CD_SIG: [u8; 4] = [0x50, 0x4b, 0x01, 0x02];
/// Local file header signature.
const LOCAL_SIG: [u8; 4] = [0x50, 0x4b, 0x03, 0x04];

/// Find the EOCD in the archive's tail → `(CD offset, CD size)`.
///
/// The EOCD sits at the very end of the file (a ZIP comment may follow), so it
/// is searched from the end of the given tail. `None` if the signature did not
/// fall into the tail (more must be read) — for EPUB the last ~64 KB are enough.
#[must_use]
pub fn find_eocd(tail: &[u8]) -> Option<(u64, u64)> {
    let pos = tail.windows(4).rposition(|w| w == EOCD_SIG)?;
    let e = tail.get(pos..pos + 22)?;
    let cd_size = u64::from(u32::from_le_bytes(e[12..16].try_into().ok()?));
    let cd_offset = u64::from(u32::from_le_bytes(e[16..20].try_into().ok()?));
    Some((cd_offset, cd_size))
}

/// Parse the Central Directory (its raw bytes) into a list of entries.
#[must_use]
pub fn parse_central_dir(cd: &[u8]) -> Vec<ZipEntry> {
    let mut out = Vec::new();
    let mut i = 0;
    while i + 46 <= cd.len() && cd[i..i + 4] == CD_SIG {
        let u16at = |o: usize| u16::from_le_bytes([cd[i + o], cd[i + o + 1]]);
        let u32at = |o: usize| {
            cd.get(i + o..i + o + 4)
                .and_then(|b| b.try_into().ok())
                .map_or(0, u32::from_le_bytes)
        };
        let method = u16at(10);
        let comp_size = u64::from(u32at(20));
        let name_len = u16at(28) as usize;
        let extra_len = u16at(30) as usize;
        let comment_len = u16at(32) as usize;
        let local_offset = u64::from(u32at(42));
        let name = cd
            .get(i + 46..i + 46 + name_len)
            .map(|b| String::from_utf8_lossy(b).into_owned())
            .unwrap_or_default();
        out.push(ZipEntry {
            name,
            method,
            local_offset,
            comp_size,
        });
        i += 46 + name_len + extra_len + comment_len;
    }
    out
}

/// Decompress the data of a single `entry` from a chunk that holds its LOCAL header.
///
/// `raw[0]` = the `entry.local_offset` position in the archive; `raw` must cover
/// the local header + `comp_size` bytes of data. `None` if the chunk is too
/// small, the header is malformed, or the compression method is not `stored`/`deflate`.
#[must_use]
pub fn inflate_entry(raw: &[u8], entry: &ZipEntry) -> Option<Vec<u8>> {
    if raw.len() < 30 || raw[0..4] != LOCAL_SIG {
        return None;
    }
    let name_len = u16::from_le_bytes([raw[26], raw[27]]) as usize;
    let extra_len = u16::from_le_bytes([raw[28], raw[29]]) as usize;
    let start = 30 + name_len + extra_len;
    let data = raw.get(start..start + usize::try_from(entry.comp_size).ok()?)?;
    match entry.method {
        0 => Some(data.to_vec()),
        8 => {
            let mut out = Vec::new();
            flate2::read::DeflateDecoder::new(data)
                .read_to_end(&mut out)
                .ok()?;
            Some(out)
        }
        _ => None,
    }
}

/// Decompress only the FIRST `max_out` bytes of an entry, without expanding it whole.
///
/// For metadata at the start of an embedded file (FB2 `<description>` inside a
/// `.fb2.zip`). `raw` starts at the local header and may contain only a PREFIX
/// of the compressed data (the deflate stream's tail then breaks off — we take
/// what managed to decompress). `None` if the header is malformed or the method is unknown.
#[must_use]
pub fn inflate_entry_prefix(raw: &[u8], method: u16, max_out: usize) -> Option<Vec<u8>> {
    if raw.len() < 30 || raw[0..4] != LOCAL_SIG {
        return None;
    }
    let name_len = u16::from_le_bytes([raw[26], raw[27]]) as usize;
    let extra_len = u16::from_le_bytes([raw[28], raw[29]]) as usize;
    let data = raw.get(30 + name_len + extra_len..)?;
    match method {
        0 => Some(data[..max_out.min(data.len())].to_vec()),
        8 => {
            // Read up to max_out bytes; a stream cutoff on the prefix is
            // expected, so we return what was decompressed (read only returns Err after failing to write the remainder).
            let mut dec = flate2::read::DeflateDecoder::new(data);
            let mut out = vec![0_u8; max_out];
            let mut filled = 0;
            while filled < max_out {
                match dec.read(&mut out[filled..]) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => filled += n,
                }
            }
            out.truncate(filled);
            (!out.is_empty()).then_some(out)
        }
        _ => None,
    }
}
