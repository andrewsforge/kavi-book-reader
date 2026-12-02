//! One bounded startup worker, after storage access and before opening a book.

use dioxus::prelude::*;

/// Initialize the process catalog outside the UI thread. None means still loading.
/// Discovery restarts only when file access is granted; failures require relaunch.
#[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument)]
pub fn use_catalog(allowed: bool) -> Option<bool> {
    let result = use_resource(use_reactive!(|(allowed)| async move {
        if !allowed {
            return false;
        }
        if super::CATALOG.get().is_some() {
            return true;
        }
        #[cfg(target_os = "android")]
        let system_paths = {
            let mut eval = document::eval("try { dioxus.send(window.KaviFonts ? JSON.parse(window.KaviFonts.files()) : null); } catch (error) { dioxus.send(null); }");
            tokio::time::timeout(
                std::time::Duration::from_secs(10),
                eval.recv::<Option<Vec<String>>>(),
            )
            .await
            .ok()
            .and_then(Result::ok)
            .flatten()
        };
        #[cfg(not(target_os = "android"))]
        let system_paths = None;
        match tokio::task::spawn_blocking(move || super::catalog::scan(system_paths)).await {
            Ok(catalog) => match super::CATALOG.set(catalog) {
                Ok(()) => true,
                Err(_) => super::CATALOG.get().is_some(),
            },
            Err(error) => {
                #[cfg(all(debug_assertions, feature = "trace_logs"))]
                tracing::warn!(panic = error.is_panic(), "Font catalog worker failed");
                #[cfg(feature = "perf_metrics")]
                crate::perf_metrics::record(crate::perf_metrics::Event::FontCatalogFailure);
                drop(error);
                false
            }
        }
    }));
    let ready = result.read().as_ref().copied();
    #[cfg(feature = "perf_metrics")]
    use_effect(use_reactive!(|(ready)| {
        if ready == Some(true) {
            if let Ok(json) = serde_json::to_string(super::system_fonts()) {
                document::eval(&format!("window.__kaviFontCatalog={json};"));
            }
        }
    }));
    ready
}
