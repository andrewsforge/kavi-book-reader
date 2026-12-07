//! The owned blocking-work boundary for every pagination-cache access.
//!
//! Callers capture the complete key and value before dispatch, so an accepted
//! write keeps its origin whatever book is current later. Every task has an
//! owner that awaits it; a write is awaited only after its pages are published,
//! so disk completion never gates page publication or header readiness.

use super::Lookup;
use sha2::{Digest as _, Sha256};

// Includes complete addressed pages and numeric reconstruction data, never HTML.
pub(super) const MAX_RECORD: usize = 64 * 1024 * 1024;

fn checksum(key: &str, body: &str) -> String {
    let mut hash = Sha256::new();
    hash.update(b"kavi-completed-layout-v1\0");
    hash.update(key.as_bytes());
    hash.update([0]);
    hash.update(body.as_bytes());
    format!("{:x}", hash.finalize())
}

struct Encoding(Vec<u8>);

impl std::io::Write for Encoding {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        if data.len() > MAX_RECORD.saturating_sub(self.0.len()) {
            return Err(std::io::Error::other(
                "Completed layout exceeds the snapshot bound",
            ));
        }
        self.0.extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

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
        Lookup::Unavailable => Lookup::Unavailable,
        Lookup::Missing => Lookup::Missing,
        Lookup::Corrupt => Lookup::Corrupt,
        Lookup::Hit(text) => {
            let Some((digest, payload)) = text.split_once('\n') else {
                return Lookup::Corrupt;
            };
            if digest.len() != 64 || checksum(&key, payload) != digest {
                return Lookup::Corrupt;
            }
            match serde_json::from_str::<T>(payload) {
                Ok(value) if valid(&value) => Lookup::Hit(value),
                _ => Lookup::Corrupt,
            }
        }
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
pub fn store(
    key: String,
    value: super::Completed,
    #[cfg(feature = "perf_metrics")] generation: u64,
) -> Write {
    tokio::task::spawn_blocking(move || {
        if value.residual.is_some() && !value.is_valid() {
            return Err("Incomplete residual snapshot".into());
        }
        let mut bytes = Encoding(vec![b'0'; 64]);
        bytes.0.push(b'\n');
        serde_json::to_writer(&mut bytes, &value).map_err(|error| error.to_string())?;
        let mut text = String::from_utf8(bytes.0).map_err(|error| error.to_string())?;
        let digest = checksum(&key, &text[65..]);
        text.replace_range(..64, &digest);
        super::write(&key, &text)?;
        #[cfg(feature = "perf_metrics")]
        if value.recipe.is_some() {
            crate::perf_metrics::record(crate::perf_metrics::Event::LayoutSnapshot {
                generation,
                outcome: if value.residual.is_some() {
                    "residual_stored"
                } else {
                    "stored"
                },
                pages: value.pages.len(),
            });
        }
        Ok(text.len())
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
