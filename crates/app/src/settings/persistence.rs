//! Distinguish absent profiles from failed reads without creating a database on load.

use super::{db_path, Settings, KEY, TABLE};
use redb::Database;
use sha2::{Digest, Sha256};

/// Fingerprint of the exact acknowledged serialized Settings value.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Receipt([u8; 32]);

impl Receipt {
    fn of(encoded: &str) -> Self {
        Self(Sha256::digest(encoded.as_bytes()).into())
    }
}

/// Fingerprint a live device settings snapshot using the same persisted projection.
#[cfg(target_os = "android")]
#[must_use]
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn fingerprint(settings: &Settings) -> Option<Receipt> {
    serde_json::to_string(settings)
        .ok()
        .as_deref()
        .map(Receipt::of)
}

/// Storage phase identifiers intentionally omit paths, credentials and raw JSON.
#[derive(Clone, Copy, Debug)]
pub(super) enum Failure {
    Profile,
    Metadata,
    Open,
    Read,
    Decode,
    Encode,
    Write,
}

pub(super) fn read() -> Result<Option<Settings>, Failure> {
    let path = db_path().ok_or(Failure::Profile)?;
    match std::fs::metadata(&path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(Failure::Metadata),
        Ok(_) => {}
    }
    let db = Database::open(path).map_err(|_| Failure::Open)?;
    let read = db.begin_read().map_err(|_| Failure::Read)?;
    let table = match read.open_table(TABLE) {
        Ok(table) => table,
        Err(redb::TableError::TableDoesNotExist(_)) => return Ok(None),
        Err(_) => return Err(Failure::Read),
    };
    let value = table.get(KEY).map_err(|_| Failure::Read)?;
    value
        .map(|value| serde_json::from_str(value.value()).map_err(|_| Failure::Decode))
        .transpose()
}

pub(super) fn write(settings: &Settings) -> Result<Receipt, Failure> {
    let path = db_path().ok_or(Failure::Profile)?;
    let json = serde_json::to_string(settings).map_err(|_| Failure::Encode)?;
    let db = Database::create(path).map_err(|_| Failure::Open)?;
    let write = db.begin_write().map_err(|_| Failure::Write)?;
    {
        let mut table = write.open_table(TABLE).map_err(|_| Failure::Write)?;
        table
            .insert(KEY, json.as_str())
            .map_err(|_| Failure::Write)?;
    }
    write.commit().map_err(|_| Failure::Write)?;
    Ok(Receipt::of(&json))
}

#[allow(
    unused_variables,
    reason = "Distribution builds compile out all diagnostics"
)]
pub(super) fn report(operation: &'static str, success: bool, failure: Option<Failure>) {
    #[cfg(all(debug_assertions, feature = "trace_logs"))]
    tracing::debug!(operation, success, ?failure, "Settings persistence outcome");
    #[cfg(feature = "perf_metrics")]
    crate::perf_metrics::record(crate::perf_metrics::Event::SettingsStorage {
        operation,
        success,
        failure: failure.map(|value| format!("{value:?}")),
    });
}
