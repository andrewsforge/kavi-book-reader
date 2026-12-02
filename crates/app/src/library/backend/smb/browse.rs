//! Share and directory browsing for the existing SMB form.

use super::{
    client_config, close_await, connect, net_await, net_next, SmbCreds, SmbFuture, SmbLocation,
    SmbNetError,
};
use crate::i18n::tr;
use futures_util::StreamExt as _;
use smb::{Client, FileAccessMask, FileCreateArgs};
use std::sync::Arc;

// ─── SMB form service (T-006): testing, browsing shares and folders, progress ───

/// List of the server's disk shares (special `…$` shares are hidden) — browsing "from the root".
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip(creds))
)]
pub fn list_shares<'a>(
    host: &'a str,
    creds: &'a SmbCreds,
) -> SmbFuture<'a, Result<Vec<String>, String>> {
    Box::pin(list_shares_inner(host, creds))
}

async fn list_shares_inner(host: &str, creds: &SmbCreds) -> Result<Vec<String>, String> {
    if crate::book_open::network::is_offline() {
        return Err("network unavailable".to_owned());
    }
    let client = Client::new(client_config());
    let user = if creds.is_anonymous() {
        "guest".to_owned()
    } else if creds.domain.is_empty() {
        creds.user.clone()
    } else {
        format!(r"{}\{}", creds.domain, creds.user)
    };
    net_await(client.ipc_connect(host, &user, creds.password.clone()))
        .await
        .map_err(SmbNetError::into_string)?;
    let shares = match net_await(client.list_shares(host)).await {
        Ok(shares) => shares,
        Err(SmbNetError::Other(msg)) => {
            // Samba rejects the srvsvc NDR64 syntax (an smb-rs RPC limitation):
            // share listing is unavailable — we suggest entering the share manually.
            if msg.contains("ProposedTransferSyntaxesNotSupported")
                || msg.contains("ProviderRejection")
            {
                return Err(tr("smb.err.no_share_listing"));
            }
            return Err(msg);
        }
        Err(error) => return Err(error.into_string()),
    };
    let mut out: Vec<String> = shares
        .iter()
        .filter_map(|s| s.netname.as_ref().map(|n| (**n).to_string()))
        .filter(|n| !n.ends_with('$') && !n.is_empty())
        .collect();
    out.sort();
    close_await(client.close()).await;
    Ok(out)
}

/// One-level folders within a share (`path` '' — the share root) — browsing.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip(creds))
)]
pub fn list_dirs<'a>(
    host: &'a str,
    share: &'a str,
    path: &'a str,
    creds: &'a SmbCreds,
) -> SmbFuture<'a, Result<Vec<String>, String>> {
    Box::pin(list_dirs_inner(host, share, path, creds))
}

async fn list_dirs_inner(
    host: &str,
    share: &str,
    path: &str,
    creds: &SmbCreds,
) -> Result<Vec<String>, String> {
    let loc = SmbLocation {
        host: host.to_lowercase(),
        share: share.to_owned(),
        path: String::new(),
    };
    let (client, unc) = Box::pin(connect(&loc, creds))
        .await
        .map_err(SmbNetError::into_string)?;
    let args = FileCreateArgs::make_open_existing(FileAccessMask::new().with_generic_read(true));
    let res = net_await(client.create_file(&unc.clone().with_path(path), &args))
        .await
        .map_err(SmbNetError::into_string)?;
    let handle = Arc::new(res.unwrap_dir());
    let mut stream = net_await(smb::resource::Directory::query::<
        smb::FileDirectoryInformation,
    >(&handle, "*"))
    .await
    .map_err(SmbNetError::into_string)?;
    let mut out = Vec::new();
    while let Some(e) = net_next(stream.next())
        .await
        .map_err(SmbNetError::into_string)?
    {
        let name = e.file_name.to_string();
        if name != "." && name != ".." && e.file_attributes.directory() {
            out.push(name);
        }
    }
    out.sort();
    close_await(client.close()).await;
    Ok(out)
}

/// Form connection test: connect + open the library folder.
/// Returns the number of items at the level (the share's visible "liveness").
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip(creds))
)]
pub fn test_connection<'a>(
    host: &'a str,
    share: &'a str,
    path: &'a str,
    creds: &'a SmbCreds,
) -> SmbFuture<'a, Result<usize, String>> {
    Box::pin(async move {
        Box::pin(list_dirs(host, share, path, creds))
            .await
            .map(|v| v.len())
    })
}
