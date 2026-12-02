//! The owned blocking-work boundary for every pagination-cache access.
//!
//! Callers capture the complete key and value before dispatch, so an accepted
//! write keeps its origin whatever book is current later. Every task has an
//! owner that awaits it; a write is awaited only after its pages are published,
//! so disk completion never gates page publication or header readiness.

use super::Lookup;

/// An accepted write in flight: the stored byte count or the storage error.
/// Its owner awaits it with [`finish`].
pub type Write = tokio::task::JoinHandle<Result<usize, String>>;

/// Open the shared handle on the blocking pool while the page owner mounts.
///
/// The owner joins the task before its lookup; `false` means unavailable
/// storage, so that request makes no second open attempt.
#[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument)]
#[must_use]
pub fn open() -> tokio::task::JoinHandle<bool> {
    tokio::task::spawn_blocking(|| super::db().is_some())
}

/// Read, decode and structurally check one entry on the blocking pool.
///
/// A worker failure is reported as unavailable storage, never as a hit.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip(valid))
)]
pub async fn load<T>(key: String, valid: fn(&T) -> bool) -> Lookup<T>
where
    T: serde::de::DeserializeOwned + Send + 'static,
{
    let task = tokio::task::spawn_blocking(move || match super::read(&key) {
        Err(()) => Lookup::Unavailable,
        Ok(None) => Lookup::Missing,
        Ok(Some(text)) => match serde_json::from_str::<T>(&text) {
            Ok(value) if valid(&value) => Lookup::Hit(value),
            _ => Lookup::Corrupt,
        },
    });
    task.await.unwrap_or(Lookup::Unavailable)
}

/// Encode and write one accepted value on the blocking pool.
///
/// The returned task belongs to the caller, which awaits it with [`finish`]
/// after publication; a failure leaves visible pages and history untouched and
/// is not retried.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip(value))
)]
#[must_use]
pub fn store<T>(key: String, value: T) -> Write
where
    T: serde::Serialize + Send + 'static,
{
    tokio::task::spawn_blocking(move || {
        let text = serde_json::to_string(&value).map_err(|error| error.to_string())?;
        super::write(&key, &text).map(|()| text.len())
    })
}

/// Await an owned write: the stored byte count, or the storage or worker error.
///
/// # Errors
///
/// Returns the database/encoding error text, or the worker's join failure.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub async fn finish(write: Write) -> Result<usize, String> {
    write.await.map_err(|error| error.to_string())?
}
