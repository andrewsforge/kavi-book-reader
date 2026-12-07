//! Completed pagination results in redb (`pagination.redb` in the profile).
//!
//! One process-wide handle serves the completed native results (`native|…`,
//! see [`Completed`]); entries of the removed `WebView` namespace are never
//! read again and keep their stored bytes. Keys capture every layout
//! input, including `LAYOUT_VERSION`, so a renderer change is an automatic miss
//! and old formats are never reinterpreted. Every read and write, including its
//! JSON encoding, runs on owned blocking work ([`load`], [`store`]); the UI
//! executor performs no database I/O.

mod result;
pub mod snapshot;
mod worker;

pub use result::{native_key, table_record, Completed, Measured};
pub use worker::{finish, load, open, store, Write};

use redb::{Database, TableDefinition};
use std::sync::{Arc, Mutex};

const TABLE: TableDefinition<&str, &str> = TableDefinition::new("pages");

static DATABASE: Mutex<Option<Arc<Database>>> = Mutex::new(None);

fn db() -> Option<Arc<Database>> {
    let mut shared = DATABASE.lock().ok()?;
    if let Some(database) = shared.as_ref() {
        return Some(database.clone());
    }
    let path = crate::settings::profile_dir()?.join("pagination.redb");
    let database = Arc::new(Database::create(path).ok()?);
    *shared = Some(database.clone());
    drop(shared);
    Some(database)
}

/// Outcome of a cache lookup. Each outcome other than `Hit` permits normal
/// calculation; only `Unavailable` also withholds the later write-back.
pub enum Lookup<T> {
    /// A decoded, structurally valid value; still unverified against current input.
    Hit(T),
    /// No entry or no table yet, including every key of another renderer version.
    Missing,
    /// An entry exists but does not decode or is structurally invalid.
    Corrupt,
    /// The profile/database could not be opened or read, or the worker failed.
    Unavailable,
}

#[cfg(all(debug_assertions, feature = "trace_logs"))]
impl<T> Lookup<T> {
    /// Outcome name for trace diagnostics, without the value.
    #[must_use]
    pub const fn label(&self) -> &'static str {
        match self {
            Self::Hit(_) => "hit",
            Self::Missing => "missing",
            Self::Corrupt => "corrupt",
            Self::Unavailable => "unavailable",
        }
    }
}

/// Bound the raw value before allocating or decoding on the blocking worker.
fn read(key: &str) -> Lookup<String> {
    let Some(db) = db() else {
        return Lookup::Unavailable;
    };
    let Ok(read) = db.begin_read() else {
        return Lookup::Unavailable;
    };
    let table = match read.open_table(TABLE) {
        Ok(table) => table,
        Err(redb::TableError::TableDoesNotExist(_)) => return Lookup::Missing,
        Err(_) => return Lookup::Unavailable,
    };
    let entry = table.get(key);
    match entry {
        Ok(Some(value)) if value.value().len() <= worker::MAX_RECORD => {
            Lookup::Hit(value.value().to_owned())
        }
        Ok(Some(_)) => Lookup::Corrupt,
        Ok(None) => Lookup::Missing,
        Err(_) => Lookup::Unavailable,
    }
}

/// Blocking write of one raw value in its own transaction.
fn write(key: &str, value: &str) -> Result<(), String> {
    let db = db().ok_or_else(|| "profile directory or database unavailable".to_owned())?;
    let write = db.begin_write().map_err(|e| e.to_string())?;
    {
        let mut table = write.open_table(TABLE).map_err(|e| e.to_string())?;
        table.insert(key, value).map_err(|e| e.to_string())?;
    }
    write.commit().map_err(|e| e.to_string())
}
