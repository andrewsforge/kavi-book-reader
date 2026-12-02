//! Restore local deletion outcomes before publishing Calibre history.
use super::{writer, Durable, Owner, Phase, Record, Recovery};
use dioxus::prelude::*;

fn drain() -> Result<(Vec<super::Receipt>, Vec<String>), String> {
    let pending = crate::history::calibre::deletion::pending()?;
    let mut remaining = Vec::new();
    let mut cleaned = Vec::new();
    for receipt in pending {
        if receipt.phase == Durable::Confirmed {
            if writer::deletion::cleanup(&receipt).is_err() {
                remaining.push(receipt);
            } else {
                cleaned.push(receipt.logical);
            }
        } else {
            remaining.push(receipt);
        }
    }
    Ok((remaining, cleaned))
}

pub(super) fn install(owner: &Owner) -> Callback<()> {
    let Owner {
        mut record,
        mut shown,
        mut serial,
        mut recovery_error,
        mut deleting,
        mut recovery,
        recovering: mut recovery_running,
        pending: mut has_pending,
        ..
    } = *owner;
    let retry_recovery = use_callback(move |()| {
        if *recovery_running.peek()
            || record
                .peek()
                .as_ref()
                .is_some_and(|value| value.phase.busy())
        {
            return;
        }
        recovery_running.set(true);
        spawn(async move {
            let result = tokio::task::spawn_blocking(drain).await;
            if let Ok(Ok((mut pending, cleaned))) = result {
                has_pending.set(!pending.is_empty());
                if deleting
                    .peek()
                    .as_ref()
                    .is_some_and(|path| cleaned.contains(path))
                {
                    deleting.set(None);
                }
                if record
                    .peek()
                    .as_ref()
                    .is_some_and(|value| cleaned.contains(&value.logical))
                {
                    record.set(None);
                    shown.set(false);
                }
                let cleanup_failed = pending
                    .iter()
                    .any(|receipt| receipt.phase == Durable::Confirmed);
                pending.sort_by_key(|receipt| receipt.phase == Durable::Unknown);
                if pending.is_empty() && record.peek().is_none() {
                    shown.set(false);
                }
                // The application serializes destructive work. Retain the first pending
                // operation; subsequent startup recovery drains confirmed receipts too.
                if let Some(receipt) = pending
                    .into_iter()
                    .next()
                    .filter(|_| record.peek().is_none())
                {
                    if receipt.phase == Durable::Confirmed {
                        deleting.set(Some(receipt.logical.clone()));
                    }
                    let next = serial.peek().wrapping_add(1);
                    serial.set(next);
                    record.set(Some(Record {
                        serial: serial(),
                        logical: receipt.logical.clone(),
                        phase: if receipt.phase == Durable::Confirmed {
                            Phase::CleanupFailed
                        } else {
                            Phase::Unknown
                        },
                        target: None,
                        receipt: Some(receipt),
                        error: None,
                    }));
                    shown.set(true);
                }
                recovery_error
                    .set(cleanup_failed.then(|| crate::i18n::tr("calibre.delete.cleanup_failed")));
                let next = if cleanup_failed {
                    Recovery::Failed
                } else {
                    Recovery::Ready
                };
                if *recovery.peek() != next {
                    recovery.set(next);
                }
            } else {
                recovery_error.set(Some(crate::i18n::tr("calibre.delete.recovery_failed")));
                recovery.set(Recovery::Failed);
                shown.set(true);
            }
            recovery_running.set(false);
        });
    });

    retry_recovery
}
