//! Network layer of the SMB backend: connecting to a share and reading files
//! (in full, head, tail, range) on top of the `smb` crate.

use std::str::FromStr as _;

use smb::{Client, FileAccessMask, FileCreateArgs, UncPath};

use super::{client_config, close_await, net_await, SmbLocation, SmbNetError};
use crate::library::creds::SmbCreds;

/// Seconds between the FILETIME (1601) and Unix (1970) epochs.
const FILETIME_UNIX_OFFSET: u64 = 11_644_473_600;

/// Connect to a share: anonymous guest (`user` is empty) or NTLM
/// `[domain\]user` + password.
pub(super) async fn connect(
    loc: &SmbLocation,
    creds: &SmbCreds,
) -> Result<(Client, UncPath), SmbNetError> {
    if crate::book_open::network::is_offline() {
        return Err(SmbNetError::Other("network unavailable".to_owned()));
    }
    let client = Client::new(client_config());
    let unc = UncPath::from_str(&format!(r"\\{}\{}", loc.host, loc.share))
        .map_err(|e| SmbNetError::Other(e.to_string()))?;
    let user = if creds.is_anonymous() {
        "guest".to_owned()
    } else if creds.domain.is_empty() {
        creds.user.clone()
    } else {
        format!(r"{}\{}", creds.domain, creds.user)
    };
    #[cfg(all(debug_assertions, feature = "trace_logs"))]
    tracing::debug!(host = %loc.host, share = %loc.share, user = %user, anonymous = creds.is_anonymous(), "smb connect…");
    match net_await(client.share_connect(&unc, &user, creds.password.clone())).await {
        Ok(()) => {
            #[cfg(all(debug_assertions, feature = "trace_logs"))]
            tracing::debug!("smb connect OK");
            Ok((client, unc))
        }
        Err(e) => {
            #[cfg(all(debug_assertions, feature = "trace_logs"))]
            tracing::warn!(error = ?e, "smb connect FAIL");
            Err(e)
        }
    }
}

/// FILETIME → Unix seconds.
pub(super) fn unix_secs(t: smb::binrw_util::file_time::FileTime) -> u64 {
    t.since_epoch()
        .as_secs()
        .saturating_sub(FILETIME_UNIX_OFFSET)
}

/// Full read of a remote file into memory (for opening a whole book).
pub(super) async fn read_all(
    client: &Client,
    unc: &UncPath,
    rel: &str,
    size_hint: u64,
) -> Result<Vec<u8>, SmbNetError> {
    let args = FileCreateArgs::make_open_existing(FileAccessMask::new().with_generic_read(true));
    let res = net_await(client.create_file(&unc.clone().with_path(rel), &args)).await?;
    let file = res.unwrap_file();
    let mut out = Vec::with_capacity(usize::try_from(size_hint).unwrap_or(0));
    let mut buf = vec![0_u8; 256 * 1024];
    let mut pos = 0_u64;
    loop {
        let n = net_await(file.read_block(&mut buf, pos, None, false)).await?;
        if n == 0 {
            break;
        }
        out.extend_from_slice(&buf[..n]);
        pos += n as u64;
    }
    close_await(file.close()).await;
    Ok(out)
}

/// Read only the FIRST `max` bytes of a file — the head for FB2 metadata
/// (title/author are at the beginning), without fetching the whole file over the network.
pub(super) async fn read_head(
    client: &Client,
    unc: &UncPath,
    rel: &str,
    max: u64,
) -> Result<Vec<u8>, SmbNetError> {
    read_range(client, unc, rel, 0, max).await
}

/// Read the range `[offset, offset+len)` of a file — pointwise reading of a
/// single zip entry (the EPUB cover by offset from the central directory).
pub(super) async fn read_range(
    client: &Client,
    unc: &UncPath,
    rel: &str,
    offset: u64,
    len: u64,
) -> Result<Vec<u8>, SmbNetError> {
    let args = FileCreateArgs::make_open_existing(FileAccessMask::new().with_generic_read(true));
    let res = net_await(client.create_file(&unc.clone().with_path(rel), &args)).await?;
    let file = res.unwrap_file();
    let mut out = Vec::new();
    let mut buf = vec![0_u8; 64 * 1024];
    let mut pos = offset;
    let end = offset + len;
    while pos < end {
        let n = net_await(file.read_block(&mut buf, pos, None, false)).await?;
        if n == 0 {
            break;
        }
        let take = n.min(usize::try_from(end - pos).unwrap_or(n));
        out.extend_from_slice(&buf[..take]);
        pos += take as u64;
    }
    close_await(file.close()).await;
    Ok(out)
}

/// Read the TAIL of a file — the last `tail` bytes (or all of it, if smaller).
/// The FB2 cover (`<binary>`) and the EPUB zip index are at the end of the file.
pub(super) async fn read_tail(
    client: &Client,
    unc: &UncPath,
    rel: &str,
    size: u64,
    tail: u64,
) -> Result<Vec<u8>, SmbNetError> {
    let want = tail.min(size);
    read_range(client, unc, rel, size - want, want).await
}
