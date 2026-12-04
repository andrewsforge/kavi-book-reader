//! Dedicated updater check storage; accepted writes are completed by the root owner.

use super::{error::Error, state::State};
use dioxus::{
    core::{spawn_forever, Task},
    prelude::*,
};
use redb::{Database, ReadableTable, TableDefinition};
use rustix::fs::{renameat_with, RenameFlags, CWD};
use std::fs::OpenOptions;
use std::os::unix::fs::OpenOptionsExt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::sync::{oneshot, Notify, Semaphore};

const TABLE: TableDefinition<&str, &str> = TableDefinition::new("update_checks");
const KEY: &str = "current";
static ACTIVE: GlobalSignal<Option<Task>> = Signal::global(|| None);
static WORKER: Semaphore = Semaphore::const_new(1);
static UNCERTAIN: AtomicBool = AtomicBool::new(false);
static SETTLED: Notify = Notify::const_new();

/// Await actual disk-worker completion after a caller deadline, without polling.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) async fn settled() {
    loop {
        let notified = SETTLED.notified();
        if ACTIVE.peek().is_none() {
            return;
        }
        notified.await;
    }
}

/// Load/init the updater's own record without coupling it to appearance settings.
///
/// The root owns the disk worker and finishes a started transaction even when the
/// UI waiter times out. A failed acknowledgement fences further work in this process.
///
/// # Errors
/// Reports overlap, unavailable/corrupt/unknown-schema storage, or a deadline failure.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) async fn load() -> Result<State, Error> {
    run(None).await
}

/// Save one validated check record using its current revision as compare-and-commit input.
///
/// The same root-owned worker drains accepted writes after caller cancellation.
/// No native operation fields exist in this Rust-owned record.
///
/// # Errors
/// Rejects stale revisions, invalid state, unreadable storage and uncertain commits.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) async fn save(state: State) -> Result<State, Error> {
    run(Some(state)).await
}

async fn run(state: Option<State>) -> Result<State, Error> {
    if ACTIVE.peek().is_some() {
        return Err(Error::Busy);
    }
    let permit = WORKER.try_acquire().map_err(|_| Error::Busy)?;
    let deadline = Instant::now() + Duration::from_secs(10);
    let (send, receive) = oneshot::channel();
    let task = spawn_forever(async move {
        let result = tokio::task::spawn_blocking(move || {
            let _permit = permit;
            state.map_or_else(load_disk, save_disk)
        })
        .await
        .map_err(|_| {
            UNCERTAIN.store(true, Ordering::Release);
            Error::PersistenceUncertain
        })
        .and_then(|value| value);
        *ACTIVE.write() = None;
        SETTLED.notify_waiters();
        if send.send(result).is_err() {
            #[cfg(all(debug_assertions, feature = "trace_logs"))]
            tracing::debug!("Updater check storage settled without its UI waiter");
        }
    });
    *ACTIVE.write() = Some(task);
    let result = tokio::time::timeout_at(tokio::time::Instant::from_std(deadline), receive)
        .await
        .map_err(|_| Error::Timeout)?
        .map_err(|_| Error::Storage)?;
    if Instant::now() >= deadline {
        Err(Error::Timeout)
    } else {
        result
    }
}

fn save_disk(state: State) -> Result<State, Error> {
    if UNCERTAIN.load(Ordering::Acquire) {
        return Err(Error::PersistenceUncertain);
    }
    let path = crate::settings::profile_dir()
        .ok_or(Error::Storage)?
        .join("updates.redb");
    let metadata = std::fs::symlink_metadata(&path).map_err(|_| Error::Storage)?;
    if !metadata.is_file() || metadata.file_type().is_symlink() {
        return Err(Error::CorruptState);
    }
    let database = Database::open(&path).map_err(|_| Error::Storage)?;
    commit(&database, Some(state.revision), state)
}

fn load_disk() -> Result<State, Error> {
    if UNCERTAIN.load(Ordering::Acquire) {
        return Err(Error::PersistenceUncertain);
    }
    let path = crate::settings::profile_dir()
        .ok_or(Error::Storage)?
        .join("updates.redb");
    let created = match std::fs::symlink_metadata(&path) {
        Ok(metadata) if metadata.is_file() && !metadata.file_type().is_symlink() => false,
        Ok(_) => return Err(Error::CorruptState),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => create_database(&path)?,
        Err(_) => return Err(Error::Storage),
    };
    let database = Database::open(&path).map_err(|_| {
        if created {
            // A newly published record must also reopen successfully before acknowledgement.
            UNCERTAIN.store(true, Ordering::Release);
            Error::PersistenceUncertain
        } else {
            Error::Storage
        }
    })?;
    let mut state = read(&database)?;
    let now = wall_time_ms()?;
    let previous_revision = state.revision;
    if state.rebase(now) {
        state = commit(&database, Some(previous_revision), state)?;
    }
    #[cfg(feature = "perf_metrics")]
    super::observations::storage::loaded(&state, created, previous_revision != state.revision, now);
    Ok(state)
}

fn create_database(path: &std::path::Path) -> Result<bool, Error> {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| Error::Storage)?
        .as_nanos();
    let temporary = path.with_file_name(format!(".updates-{}-{stamp}.redb", std::process::id()));
    // Only this successful exclusive creation authorizes removing this temporary file.
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&temporary)
        .map_err(|_| Error::Storage)?;
    drop(file);
    let publication = (|| {
        let database = Database::create(&temporary).map_err(|_| Error::Storage)?;
        commit(&database, None, State::empty())?;
        drop(database);
        std::fs::File::open(&temporary)
            .and_then(|file| file.sync_all())
            .map_err(|_| Error::Storage)?;
        // Android can deny hard links even inside private app storage. Publish with
        // atomic no-replace rename; never fall back to replacing an existing record.
        match renameat_with(CWD, &temporary, CWD, path, RenameFlags::NOREPLACE) {
            Ok(()) => Ok(true),
            Err(rustix::io::Errno::EXIST) => {
                let metadata = std::fs::symlink_metadata(path).map_err(|_| Error::Storage)?;
                if metadata.is_file() && !metadata.file_type().is_symlink() {
                    Ok(false)
                } else {
                    Err(Error::CorruptState)
                }
            }
            Err(_) => Err(Error::Storage),
        }
    })();
    if !matches!(publication, Ok(true)) {
        // A successful rename already consumed our temporary name.
        std::fs::remove_file(&temporary).map_err(|_| {
            UNCERTAIN.store(true, Ordering::Release);
            Error::PersistenceUncertain
        })?;
    }
    let created = publication?;
    std::fs::File::open(path.parent().ok_or(Error::Storage)?)
        .and_then(|directory| directory.sync_all())
        .map_err(|_| {
            UNCERTAIN.store(true, Ordering::Release);
            Error::PersistenceUncertain
        })?;
    Ok(created)
}

fn read(database: &Database) -> Result<State, Error> {
    let read = database.begin_read().map_err(|_| Error::Storage)?;
    let table = read.open_table(TABLE).map_err(|_| Error::CorruptState)?;
    let value = table
        .get(KEY)
        .map_err(|_| Error::Storage)?
        .ok_or(Error::CorruptState)?;
    State::decode(value.value())
}

fn commit(database: &Database, expected: Option<u64>, mut state: State) -> Result<State, Error> {
    state.validate()?;
    if UNCERTAIN.load(Ordering::Acquire) {
        return Err(Error::PersistenceUncertain);
    }
    let write = database.begin_write().map_err(|_| Error::Storage)?;
    {
        let mut table = write.open_table(TABLE).map_err(|_| Error::Storage)?;
        let existing = table
            .get(KEY)
            .map_err(|_| Error::Storage)?
            .map(|value| State::decode(value.value()))
            .transpose()?;
        match (expected, existing) {
            (None, None) => state.revision = 0,
            (Some(expected), Some(current)) if current.revision == expected => {
                state.revision = expected
                    .checked_add(1)
                    .filter(|value| *value <= 0x7fff_ffff_ffff_ffff)
                    .ok_or(Error::InvalidState)?;
            }
            _ => return Err(Error::Conflict),
        }
        let encoded = serde_json::to_string(&state).map_err(|_| Error::InvalidState)?;
        if encoded.len() > super::state::MAX_BYTES {
            return Err(Error::InvalidState);
        }
        table
            .insert(KEY, encoded.as_str())
            .map_err(|_| Error::Storage)?;
    }
    if write.commit().is_err() {
        UNCERTAIN.store(true, Ordering::Release);
        return Err(Error::PersistenceUncertain);
    }
    match read(database) {
        Ok(stored) if stored == state => Ok(stored),
        _ => {
            UNCERTAIN.store(true, Ordering::Release);
            Err(Error::PersistenceUncertain)
        }
    }
}

fn wall_time_ms() -> Result<u64, Error> {
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| Error::InvalidState)?
        .as_millis();
    let value = u64::try_from(millis).map_err(|_| Error::InvalidState)?;
    if value > 0x7fff_ffff_ffff_ffff {
        return Err(Error::InvalidState);
    }
    Ok(value)
}
