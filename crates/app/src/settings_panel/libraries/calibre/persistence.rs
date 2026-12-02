//! Root-owned configuration commits, serialized across short-lived source dialogs.

use crate::library::{
    backend::calibre::error::Error,
    creds::calibre::{self as credentials, Credentials},
};
use crate::settings::{LibraryDef, Settings};
use dioxus::{
    core::{spawn_forever, Task},
    prelude::*,
};
use tokio::sync::oneshot;

// GlobalSignal is scoped to the application root, not process-global across app instances.
static COMMIT: GlobalSignal<Option<Task>> = Signal::global(|| None);
static FAILURE: GlobalSignal<Option<Error>> = Signal::global(|| None);

/// Whether a Save/Delete commit is still using the protected source records.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(in crate::settings_panel::libraries) fn busy() -> bool {
    COMMIT.read().is_some()
}

/// Retain failures even when the initiating dialog has already disappeared.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(in crate::settings_panel::libraries) fn last_error() -> Option<Error> {
    *FAILURE.read()
}

/// Validate source revision and uniqueness before the credential worker changes storage.
///
/// # Errors
/// Reports an unavailable settings profile, a changed source or a duplicate locator.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) fn can_save(
    settings: &Settings,
    original: Option<&LibraryDef>,
    uri: &str,
) -> Result<(), Error> {
    if settings.save_blocked {
        return Err(Error::Storage);
    }
    if let Some(old) = original {
        if !settings.libraries.iter().any(|lib| lib == old) {
            return Err(Error::SourceChanged);
        }
    }
    if settings
        .libraries
        .iter()
        .any(|lib| lib.uri == uri && original.is_none_or(|old| lib.id != old.id))
    {
        return Err(Error::Duplicate);
    }
    Ok(())
}

/// Accept one verified Save. The root completes it even if its dialog is dismissed.
/// Only App-owned settings and owned inputs enter the commit; no dialog signal is retained.
///
/// # Errors
/// Returns Busy or invalid source state before any write. The receiver reports actual
/// worker/readback/retirement outcomes; dropping it does not cancel an accepted commit.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) fn save(
    mut cfg: Signal<Settings>,
    original: Option<LibraryDef>,
    uri: String,
    creds: Option<Credentials>,
) -> Result<oneshot::Receiver<Result<(), Error>>, Error> {
    if busy() {
        return Err(Error::Busy);
    }
    can_save(&cfg.peek(), original.as_ref(), &uri)?;
    let source_id = original
        .as_ref()
        .map_or_else(|| cfg.peek().next_library_id(), |lib| lib.id);
    crate::library::calibre_catalogue::changing(source_id, true);
    *FAILURE.write() = None;
    let (send, receive) = oneshot::channel();
    let task = spawn_forever(async move {
        let worker_uri = uri.clone(); // UI commit retains the destination; the worker owns its storage key.
        let worker_old = original.as_ref().map(|lib| lib.uri.clone());
        let result = tokio::task::spawn_blocking(move || {
            if worker_old.as_deref() != Some(worker_uri.as_str()) {
                crate::library::calibre_catalogue::browse::initialize(&worker_uri)?;
            }
            credentials::replace(worker_old.as_deref(), &worker_uri, creds.as_ref())
        })
        .await
        .map_err(|_| Error::Storage)
        .and_then(|result| result);
        let result = result.and_then(|()| can_save(&cfg.peek(), original.as_ref(), &uri));
        if result.is_ok() {
            cfg.with_mut(|settings| {
                if let Some(old) = original {
                    if let Some(lib) = settings.libraries.iter_mut().find(|lib| lib.id == old.id) {
                        lib.uri = uri;
                    }
                } else {
                    let id = settings.next_library_id();
                    settings.libraries.push(LibraryDef { id, uri });
                }
            });
        }
        *FAILURE.write() = result.as_ref().err().copied();
        crate::library::calibre_catalogue::changing(source_id, false);
        *COMMIT.write() = None;
        if send.send(result).is_err() {
            // The dialog is gone; its root-owned configuration commit is already settled.
            #[cfg(all(debug_assertions, feature = "trace_logs"))]
            tracing::debug!("Calibre source commit completed after dialog dismissal");
        }
    });
    *COMMIT.write() = Some(task);
    Ok(receive)
}

/// Remove exactly the captured configured source after verified credential deletion.
/// Root ownership and the shared commit gate prevent Save/Delete overlap for one key.
///
/// # Errors
/// Reports Busy/changed source before mutation; the receiver reports storage failure.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(in crate::settings_panel::libraries) fn remove(
    mut cfg: Signal<Settings>,
    lib: LibraryDef,
) -> Result<oneshot::Receiver<Result<(), Error>>, Error> {
    if busy() {
        return Err(Error::Busy);
    }
    if !cfg.peek().libraries.iter().any(|current| current == &lib) {
        return Err(Error::SourceChanged);
    }
    *FAILURE.write() = None;
    let (send, receive) = oneshot::channel();
    let source_id = lib.id;
    crate::library::calibre_catalogue::changing(source_id, true);
    let task = spawn_forever(async move {
        let uri = lib.uri.clone(); // The worker owns the key; the root retains the captured source revision.
        let result = tokio::task::spawn_blocking(move || credentials::save(&uri, None))
            .await
            .map_err(|_| Error::Storage)
            .and_then(|result| result);
        if result.is_ok() {
            cfg.with_mut(|settings| settings.libraries.retain(|current| current != &lib));
        }
        *FAILURE.write() = result.as_ref().err().copied();
        crate::library::calibre_catalogue::changing(source_id, false);
        *COMMIT.write() = None;
        if send.send(result).is_err() {
            #[cfg(all(debug_assertions, feature = "trace_logs"))]
            tracing::debug!("Calibre source removal completed after dialog dismissal");
        }
    });
    *COMMIT.write() = Some(task);
    Ok(receive)
}
