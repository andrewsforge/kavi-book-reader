//! Form cache keys and select an admission without exposing cached pages.

use super::super::computation::{Admission, Frame};
use super::super::request::{Geometry, Request};
use super::super::Outcome;
use super::channel::Channel;
use crate::fonts::proof::{self, Proof};
use crate::pagination_cache::{self, snapshot::residual, Completed, Lookup};
use tokio::sync::watch;

/// A retry must not consume the rejected snapshot, but can replace it at EOF.
#[derive(Clone, Copy)]
pub(super) enum Attempt {
    Open,
    Retry { reseed: bool },
}

fn identified(value: Option<&str>) -> Option<&str> {
    value.filter(|value| !value.is_empty() && value.len() <= 16_384)
}

/// Bind the separate mutable-font admission only for the fixed reader sheets.
/// Both the catalogue's served bytes and the live same-document faces must agree.
async fn prepare_residual(
    native: Option<&str>,
    environment: Option<&str>,
    families: &[String; 4],
    channel: &mut Channel,
    cancelled: &mut watch::Receiver<Option<Request>>,
) -> Result<Option<(String, Proof)>, Outcome> {
    let (Some(native), Some(environment)) = (native, environment) else {
        return Ok(None);
    };
    let proof = proof::prepare(families).await;
    if cancelled.has_changed().unwrap_or(true) {
        return Err(Outcome::Superseded);
    }
    let Some(proof) = proof else {
        return Ok(None);
    };
    // The active WebView bounds face loading and parks its correlated reply if
    // foreground eligibility changes. A paused owner is not a font failure.
    match channel.residual_faces(Some(&proof), cancelled).await {
        Ok(true) if proof.served() => Ok(Some((
            residual::key(native, environment, proof.fingerprint()),
            proof,
        ))),
        Ok(_) => Ok(None),
        Err(Outcome::Failed) => Err(Outcome::SnapshotRejected),
        Err(outcome) => Err(outcome),
    }
}

/// Capture both keys but never try residual admission for a fresh beginning.
pub(super) async fn admit(
    request: &Request,
    geometry: &Geometry,
    families: &[String; 4],
    opened: bool,
    attempt: Attempt,
    channel: &mut Channel,
    cancelled: &mut watch::Receiver<Option<Request>>,
) -> Result<(Frame, Admission, Option<String>), Outcome> {
    let environment = identified(geometry.environment.as_deref());
    let key = request.cache_path.as_ref().map(|path| {
        pagination_cache::native_key(
            path,
            request.mtime,
            request.size,
            families,
            &request.settings,
            [geometry.col_w, geometry.col_h, geometry.root_size],
            environment,
        )
    });
    let css = &request.reflow.book_css;
    let trusted = key.is_some()
        && environment.is_some()
        && crate::fonts::snapshot_inventory().is_some()
        // Author-provided font-face sources can change independently of the book bytes.
        && !css.as_bytes().windows(b"@font-face".len())
            .any(|token| token.eq_ignore_ascii_case(b"@font-face"));
    let candidate = match (&key, opened, attempt) {
        (Some(_), true, Attempt::Retry { .. }) => Lookup::Missing,
        (Some(key), true, Attempt::Open) => {
            pagination_cache::load(key.clone(), Completed::is_valid).await
        }
        _ => Lookup::Unavailable,
    };
    #[cfg(all(debug_assertions, feature = "trace_logs"))]
    tracing::trace!(generation = request.generation, ?key, outcome = candidate.label(),
        opening = ?geometry.opening, target = ?geometry.target, "Completed result lookup");
    let may_seed = matches!(attempt, Attempt::Open | Attempt::Retry { reseed: true });
    let residual = if opened && may_seed && !trusted && css.trim().is_empty() {
        prepare_residual(
            key.as_deref(),
            identified(geometry.residual_environment.as_deref()),
            families,
            channel,
            cancelled,
        )
        .await?
    } else {
        None
    };
    let deep = geometry
        .opening
        .as_ref()
        .is_some_and(|saved| saved.page > 64)
        || geometry.target.is_some_and(|address| address[0] > 0);
    let pending = match (&residual, deep, attempt) {
        (Some((key, _)), true, Attempt::Open) => {
            pagination_cache::load(key.clone(), Completed::is_valid).await
        }
        _ => Lookup::Unavailable,
    };
    let admission = Admission::select(candidate, pending, trusted, &request.reflow);
    let (residual_key, proof) = residual.unzip();
    let frame = Frame {
        col_w: geometry.col_w,
        col_h: geometry.col_h,
        root_size: geometry.root_size,
        key,
        trusted,
        proof,
    };
    Ok((frame, admission, residual_key))
}
