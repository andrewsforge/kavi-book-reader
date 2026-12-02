//! Access to one remote book.

use super::net::read_all;
use super::{
    close_await, connect, net_await, net_next, parse, unix_secs, SmbCreds, SmbFuture, SmbLocation,
    SmbNetError,
};
use futures_util::StreamExt as _;
use smb::{FileAccessMask, FileCreateArgs};
use std::sync::Arc;

/// Remote metadata of a single book file (background revalidation of the cache
/// of the last opened book): (size, mtime).
pub fn fetch_meta<'a>(
    virt_path: &'a str,
    creds: &'a SmbCreds,
) -> SmbFuture<'a, Result<(u64, u64), String>> {
    Box::pin(fetch_meta_inner(virt_path, creds))
}

#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip(creds))
)]
async fn fetch_meta_inner(virt_path: &str, creds: &SmbCreds) -> Result<(u64, u64), String> {
    let (loc_root, rel) = split_virtual(virt_path).ok_or("not an smb path")?;
    let (client, unc) = Box::pin(connect(&loc_root, creds))
        .await
        .map_err(SmbNetError::into_string)?;
    let dir = rel.rsplit_once('/').map_or("", |(d, _)| d);
    let name = rel.rsplit('/').next().unwrap_or(&rel);
    let full_dir = if loc_root.path.is_empty() {
        dir.to_owned()
    } else if dir.is_empty() {
        loc_root.path.clone()
    } else {
        format!("{}/{dir}", loc_root.path)
    };
    let args = FileCreateArgs::make_open_existing(FileAccessMask::new().with_generic_read(true));
    let res = net_await(client.create_file(&unc.clone().with_path(&full_dir), &args))
        .await
        .map_err(SmbNetError::into_string)?;
    let handle = Arc::new(res.unwrap_dir());
    let mut stream = net_await(smb::resource::Directory::query::<
        smb::FileDirectoryInformation,
    >(&handle, name))
    .await
    .map_err(SmbNetError::into_string)?;
    let mut meta = None;
    while let Some(e) = net_next(stream.next())
        .await
        .map_err(SmbNetError::into_string)?
    {
        if e.file_name == name {
            meta = Some((e.end_of_file, unix_secs(e.last_write_time)));
        }
    }
    close_await(client.close()).await;
    meta.ok_or_else(|| "file not found on the share".to_owned())
}

/// Download a book by its virtual path.
pub fn download<'a>(
    virt_path: &'a str,
    creds: &'a SmbCreds,
) -> SmbFuture<'a, Result<Vec<u8>, String>> {
    Box::pin(download_inner(virt_path, creds))
}

#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip(creds))
)]
async fn download_inner(virt_path: &str, creds: &SmbCreds) -> Result<Vec<u8>, String> {
    let (loc_root, rel) = split_virtual(virt_path).ok_or("not an smb path")?;
    let (client, unc) = Box::pin(connect(&loc_root, creds))
        .await
        .map_err(SmbNetError::into_string)?;
    let full = if loc_root.path.is_empty() {
        rel.clone()
    } else {
        format!("{}/{rel}", loc_root.path)
    };
    let bytes = read_all(&client, &unc, &full, 0)
        .await
        .map_err(SmbNetError::into_string)?;
    close_await(client.close()).await;
    Ok(bytes)
}

/// A book's virtual path → (the share ROOT location, the file path relative to
/// the LIBRARY). The library root is determined from the settings' library list
/// (the longest matching root) — failing that, from the full path.
fn split_virtual(virt: &str) -> Option<(SmbLocation, String)> {
    let loc = parse(virt)?; // host/share/full-path-with-file
    let full = loc.path.clone();
    let (dir_path, file) = full
        .rsplit_once('/')
        .map_or(("", full.as_str()), |(d, f)| (d, f));
    // The library root does not matter for access: the connection goes to the
    // share, the file path is relative to the share.
    let rel = if dir_path.is_empty() {
        file.to_owned()
    } else {
        format!("{dir_path}/{file}")
    };
    Some((
        SmbLocation {
            host: loc.host,
            share: loc.share,
            path: String::new(),
        },
        rel,
    ))
}
