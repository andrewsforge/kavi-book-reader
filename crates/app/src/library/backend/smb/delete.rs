//! Single-file SMB disposal with retained identity and native absence statuses.

use super::{error::net_deadline, net::connect, parse};
use crate::library::{
    creds::CredentialStore as _,
    delete::{Error, Snapshot, Target},
};
use smb::{
    FileAccessMask, FileAllInformation, FileCreateArgs, FileDispositionInformation, Resource,
    Status,
};

/// Stable share-local file identity captured before confirmation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Identity {
    index: u64,
    created: std::time::Duration,
    modified: std::time::Duration,
    size: u64,
}

/// Capture a remote file without downloading it or asking for delete permission.
///
/// # Errors
/// Rejects unsafe URIs, changed catalog metadata and remote/handle-close failures.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub async fn capture(target: &Target) -> Result<Snapshot, Error> {
    Box::pin(access(target, false))
        .await
        .map(|value| value.map_or(Snapshot::Absent, Snapshot::Remote))
}

/// Reopen the captured file, validate its identity, dispose it and await close.
///
/// # Errors
/// Rejects replacements and denied disposal; ambiguous mutation timeouts remain uncertain.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub async fn remove(target: &Target) -> Result<(), Error> {
    Box::pin(access(target, true)).await.map(|_| ())
}

async fn access(target: &Target, remove: bool) -> Result<Option<Identity>, Error> {
    let mut location = parse(&target.path).ok_or(Error::Invalid)?;
    if location.path.is_empty()
        || location.path.contains(['\\', '\0'])
        || location
            .path
            .split('/')
            .any(|segment| segment.is_empty() || segment == "." || segment == "..")
    {
        return Err(Error::Invalid);
    }
    let relative = std::mem::take(&mut location.path);
    let credentials = crate::library::creds::store()
        .get(&target.uri)
        .unwrap_or_default();
    let (client, unc) = Box::pin(connect(&location, &credentials))
        .await
        .map_err(|error| Error::Source(error.into_string()))?;
    let mut args = FileCreateArgs::make_open_existing(
        FileAccessMask::new()
            .with_file_read_attributes(true)
            .with_delete(remove),
    );
    args.options = args.options.with_non_directory_file(true);
    let opened = Box::pin(net_deadline(
        client.create_file(&unc.with_path(&relative), &args),
    ))
    .await
    .map_err(|error| Error::Source(error.to_string()));
    let result = match opened {
        Ok(Ok(Resource::File(file))) => {
            let identity =
                match Box::pin(net_deadline(file.query_info::<FileAllInformation>())).await {
                    Ok(Ok(info)) => identity(&info, target),
                    Ok(Err(error)) => Err(Error::Source(error.to_string())),
                    Err(error) => Err(Error::Source(error.to_string())),
                };
            let disposed = match identity {
                Ok(value) if !remove => Ok(Some(value)),
                Ok(value) if target.snapshot == Snapshot::Remote(value.clone()) => {
                    match Box::pin(net_deadline(file.set_info(FileDispositionInformation {
                        delete_pending: true.into(),
                    })))
                    .await
                    {
                        Ok(Ok(())) => Ok(Some(value)),
                        Ok(Err(error)) => Err(Error::Source(error.to_string())),
                        Err(_) => Err(Error::Uncertain),
                    }
                }
                Ok(_) => Err(Error::Changed),
                Err(error) => Err(error),
            };
            let closed = Box::pin(net_deadline(file.close())).await;
            match (disposed, closed) {
                (Ok(value), Ok(Ok(()))) => Ok(value),
                (Err(error), _) => Err(error),
                (Ok(_), _) if remove => Err(Error::Uncertain),
                (Ok(_), Ok(Err(error))) => Err(Error::Source(error.to_string())),
                (Ok(_), Err(error)) => Err(Error::Source(error.to_string())),
            }
        }
        Ok(Ok(_)) => Err(Error::Invalid),
        Ok(Err(error)) if absent(&error) => Ok(None),
        Ok(Err(error)) => Err(Error::Source(error.to_string())),
        Err(error) => Err(error),
    };
    let closed = Box::pin(net_deadline(client.close())).await;
    match (result, closed) {
        (Ok(value), Ok(Ok(()))) => Ok(value),
        (Err(error), _) => Err(error),
        (Ok(_), _) if remove => Err(Error::Uncertain),
        (Ok(_), Ok(Err(error))) => Err(Error::Source(error.to_string())),
        (Ok(_), Err(error)) => Err(Error::Source(error.to_string())),
    }
}

fn identity(info: &FileAllInformation, target: &Target) -> Result<Identity, Error> {
    let modified = info.basic.last_write_time.since_epoch();
    let mtime = modified.as_secs().saturating_sub(11_644_473_600);
    if info.standard.directory.into() {
        return Err(Error::Invalid);
    }
    if info.standard.end_of_file != target.size || mtime != target.mtime {
        return Err(Error::Changed);
    }
    Ok(Identity {
        index: info.internal.index_number,
        created: info.basic.creation_time.since_epoch(),
        modified,
        size: info.standard.end_of_file,
    })
}

const fn absent(error: &smb::Error) -> bool {
    matches!(error, smb::Error::ReceivedErrorMessage(status, _)
        if *status == Status::U32_OBJECT_NAME_NOT_FOUND
            || *status == Status::U32_OBJECT_PATH_NOT_FOUND)
}
