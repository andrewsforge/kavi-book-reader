//! Application-owned Android identity and updater persistence initialization.
//!
//! Identity/storage initialization itself is local. The shared coordinator admits
//! foreground checks after bootstrap; the native owner runs only accepted downloads.
//! Retained resources live above the retried reader application boundary.

#[cfg(target_os = "android")]
mod check;
#[cfg(target_os = "android")]
pub mod checkpoint;
#[cfg(target_os = "android")]
mod checksum;
#[cfg(target_os = "android")]
mod continuation;
#[cfg(target_os = "android")]
mod coordinator;
#[cfg(target_os = "android")]
pub use coordinator::use_bootstrap;
#[cfg(target_os = "android")]
mod dialog;
#[cfg(target_os = "android")]
mod discovery;
#[cfg(target_os = "android")]
mod download;
#[cfg(target_os = "android")]
mod error;
#[cfg(target_os = "android")]
mod http;
#[cfg(target_os = "android")]
mod identity;
#[cfg(target_os = "android")]
mod initialization;
#[cfg(target_os = "android")]
mod install;
#[cfg(target_os = "android")]
mod journal;
#[cfg(target_os = "android")]
mod native;
#[cfg(all(target_os = "android", feature = "perf_metrics"))]
pub mod observations;
#[cfg(target_os = "android")]
mod preferences;
#[cfg(target_os = "android")]
mod presentation;
#[cfg(target_os = "android")]
pub use presentation::UpdatePresentation;
#[cfg(target_os = "android")]
pub mod recovery;
#[cfg(target_os = "android")]
mod release;
#[cfg(target_os = "android")]
mod request;
#[cfg(target_os = "android")]
mod schedule;
#[cfg(target_os = "android")]
pub mod settings_control;
#[cfg(target_os = "android")]
mod state;
#[cfg(target_os = "android")]
mod storage;
#[cfg(target_os = "android")]
mod transaction;

/// Retain installed identity and separate updater owners in the application scope.
///
/// Install in `Root`, above the retried `App` error boundary. Native identity and
/// journal loading share one ordered JNI admission; independent Rust storage uses
/// its own bounded disk worker. Failure never replaces unreadable data with defaults.
#[cfg(target_os = "android")]
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn install() {
    use dioxus::prelude::*;

    let native = use_resource(move || async move {
        let (identity, journal) = match request::initialize().await {
            Ok(value) => (value.identity, value.journal),
            Err(error) => (Err(error), Err(error)),
        };
        #[cfg(feature = "perf_metrics")]
        {
            observations::record(&identity);
            observations::storage::native(&journal);
        }
        #[cfg(all(debug_assertions, feature = "trace_logs"))]
        {
            match &identity {
                Ok(value) => tracing::debug!(
                    version_code = value.version_code,
                    runtime_sdk = value.runtime_sdk,
                    "Installed Android package identity accepted"
                ),
                Err(error) => {
                    tracing::warn!(%error, "Installed Android package identity unavailable")
                }
            }
            if let Err(error) = &journal {
                tracing::warn!(%error, "Native update journal unavailable");
            }
        }
        (identity, journal)
    });
    use_context_provider(|| native);
    let checks = use_resource(move || async move {
        let result = storage::load().await;
        #[cfg(feature = "perf_metrics")]
        observations::storage::checks(&result);
        #[cfg(all(debug_assertions, feature = "trace_logs"))]
        if let Err(error) = &result {
            tracing::warn!(%error, "Updater check storage unavailable");
        }
        result
    });
    use_context_provider(|| checks);
    discovery::install();
    coordinator::install(native, checks);
    preferences::install();
    checkpoint::install();
    transaction::install(native);
}

#[cfg(not(target_os = "android"))]
ebook_engine::traceable_const! {
    /// Android updates are unsupported here; no platform request or worker starts.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn install() {}
}
