//! Bounded process registry of the exact bytes offered through `/kavi-font/`.
//!
//! A catalogue resource is certified only when every observation in this process
//! agreed on one SHA-256 digest and the asset route really replied those bytes.

use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError};

/// Tracked resources; a key that cannot be tracked is never certified.
const MAX_RECEIPTS: usize = 1024;

/// Evidence of one catalogue resource in the current process.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Receipt {
    /// A proof pinned the digest; the asset route has not replied it yet.
    Expected,
    /// The asset route replied exactly the pinned bytes.
    Served,
    /// Another digest was observed for the key; never cleared.
    Conflicted,
}

static RECEIPTS: Mutex<BTreeMap<String, ([u8; 32], Receipt)>> = Mutex::new(BTreeMap::new());

/// SHA-256 of exact resource bytes.
pub(super) fn digest(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

/// Offer one observation of a resource; `served` marks an actual asset-route reply.
/// Returns the resulting state, or `None` when a new key does not fit the registry.
pub(super) fn observe(key: &str, bytes: &[u8], served: bool) -> Option<Receipt> {
    let digest = digest(bytes);
    // The guard is released before returning, never across a caller's next step.
    let state = {
        let mut receipts = RECEIPTS.lock().unwrap_or_else(PoisonError::into_inner);
        update(&mut receipts, key, digest, served)?
    };
    Some(state)
}

/// Apply one observation to the registry; a new key that does not fit is rejected.
fn update(
    receipts: &mut BTreeMap<String, ([u8; 32], Receipt)>,
    key: &str,
    digest: [u8; 32],
    served: bool,
) -> Option<Receipt> {
    if let Some((pinned, state)) = receipts.get_mut(key) {
        if *state != Receipt::Conflicted {
            if *pinned == digest {
                *state = if served { Receipt::Served } else { *state };
            } else {
                *state = Receipt::Conflicted;
            }
        }
        return Some(*state);
    }
    if receipts.len() >= MAX_RECEIPTS {
        return None;
    }
    let state = if served {
        Receipt::Served
    } else {
        Receipt::Expected
    };
    receipts.insert(key.to_owned(), (digest, state));
    Some(state)
}

/// Current evidence of a resource, or `None` when it was never tracked.
pub(super) fn state(key: &str) -> Option<Receipt> {
    RECEIPTS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(key)
        .map(|(_, state)| *state)
}
