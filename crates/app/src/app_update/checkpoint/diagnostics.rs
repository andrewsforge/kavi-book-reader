//! Attended observation of the same installed root checkpoint callback.

use super::{Error, Request};
use dioxus::prelude::*;

/// Ask the registered root callback to prepare a checkpoint, never an installer session.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn request() {
    document::eval("window.dispatchEvent(new Event('kavi:reading-checkpoint'));");
}

/// Route only an explicit diagnostic event, with no supplied position, path or settings.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) fn install(request: Request) {
    use_future(move || async move {
        let mut events = document::eval(
            r"
            const checkpoint = () => dioxus.send(true);
            window.addEventListener('kavi:reading-checkpoint', checkpoint);
            try { await dioxus.recv(); }
            finally { window.removeEventListener('kavi:reading-checkpoint', checkpoint); }
        ",
        );
        while events.recv::<bool>().await.is_ok() {
            let start = std::time::Instant::now();
            let (send, receive) = tokio::sync::oneshot::channel();
            request.call(send);
            let result = receive
                .await
                .map_err(|_| Error::Bridge)
                .and_then(|value| value);
            super::record(&result, start.elapsed());
            // No installation is admitted by the diagnostic event; release the real hold.
            drop(result);
        }
    });
}
