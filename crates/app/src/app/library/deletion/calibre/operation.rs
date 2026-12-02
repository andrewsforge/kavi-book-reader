//! One App-owned attempt: durable intent, server outcome, then addressed local cleanup.
#![allow(
    clippy::future_not_send,
    reason = "Callbacks and signals stay on the owning App executor; storage uses blocking workers"
)]

use super::{current, writer, Durable, Owner, Phase, Receipt, Record};
use crate::library::{
    backend::calibre::{deletion::Failure, error::Error},
    calibre_catalogue,
};
use dioxus::prelude::*;

pub(super) fn install(mut owner: Owner) -> Callback<()> {
    use_callback(move |()| {
        if *owner.recovering.peek() {
            return;
        }
        let Some(value) = owner.record.peek().clone().filter(|v| !v.phase.busy()) else {
            return;
        };
        if owner
            .deleting
            .peek()
            .as_ref()
            .is_some_and(|path| path != &value.logical)
            || matches!(value.phase, Phase::Unknown | Phase::Refused)
        {
            return;
        }
        owner.record.with_mut(|slot| {
            if let Some(value) = slot {
                value.phase = if value
                    .receipt
                    .as_ref()
                    .is_some_and(|r| r.phase == Durable::Confirmed)
                {
                    Phase::Cleaning
                } else {
                    Phase::Sending
                };
                value.error = None;
            }
        });
        owner.deleting.set(Some(value.logical.clone()));
        spawn(async move {
            run(value, &mut owner).await;
        });
    })
}

struct Failed {
    phase: Phase,
    receipt: Option<Receipt>,
    message: String,
}

impl Failed {
    fn preparation(value: &Record, error: Error) -> Self {
        Self {
            phase: if value.receipt.is_some() {
                Phase::Unknown
            } else {
                Phase::Refused
            },
            receipt: value.receipt.clone(),
            message: if error == Error::Storage {
                crate::i18n::tr("calibre.delete.storage_failed")
            } else {
                error.message()
            },
        }
    }
}

fn update(
    owner: &Owner,
    serial: u64,
    phase: Phase,
    receipt: Option<Receipt>,
    error: Option<String>,
) {
    let mut record = owner.record;
    record.with_mut(|slot| {
        if let Some(value) = slot.as_mut().filter(|v| v.serial == serial) {
            value.phase = phase;
            value.receipt = receipt;
            value.error = error;
        }
    });
}

async fn submit(value: &Record, owner: &Owner) -> Result<Receipt, Failed> {
    let target = value
        .target
        .as_ref()
        .ok_or_else(|| Failed::preparation(value, Error::SourceChanged))?;
    let scope = target.scope().clone();
    let prepared = target
        .prepare(|| current(&scope, owner.cfg))
        .await
        .map_err(|error| Failed::preparation(value, error))?;
    let receipt = Receipt::new(prepared.target(), value.serial)
        .map_err(|_| Failed::preparation(value, Error::Storage))?;
    let saved = receipt.clone();
    if !matches!(
        tokio::task::spawn_blocking(move || writer::deletion::intent(&saved)).await,
        Ok(Ok(()))
    ) {
        return Err(Failed::preparation(value, Error::Storage));
    }
    update(
        owner,
        value.serial,
        Phase::Sending,
        Some(receipt.clone()),
        None,
    );
    match prepared.send(|| current(&scope, owner.cfg)).await {
        Ok(()) => {
            let mut receipt = receipt;
            receipt.phase = Durable::Confirmed;
            update(
                owner,
                value.serial,
                Phase::Confirming,
                Some(receipt.clone()),
                None,
            );
            owner.cancel_path.call(value.logical.clone());
            calibre_catalogue::deletion::publish(scope, value.logical.clone());
            Ok(receipt)
        }
        Err(Failure::Unknown(error)) => Err(Failed {
            phase: Phase::Unknown,
            receipt: Some(receipt),
            message: error.message(),
        }),
        Err(Failure::Refused(error) | Failure::NotSent(error)) => {
            let pending = receipt.clone();
            let retired = matches!(
                tokio::task::spawn_blocking(move || writer::deletion::refused(&pending)).await,
                Ok(Ok(()))
            );
            Err(Failed {
                phase: Phase::Refused,
                receipt: if retired { None } else { Some(receipt) },
                message: if error == Error::Access {
                    crate::i18n::tr("calibre.delete.denied")
                } else {
                    error.message()
                },
            })
        }
    }
}

async fn finish(value: &Record, owner: &Owner, receipt: Receipt) -> Result<(), Failed> {
    owner.cancel_path.call(value.logical.clone());
    let saved = receipt.clone();
    if !matches!(
        tokio::task::spawn_blocking(move || writer::deletion::confirm(&saved)).await,
        Ok(Ok(()))
    ) {
        return Err(Failed {
            phase: Phase::CleanupFailed,
            receipt: Some(receipt),
            message: crate::i18n::tr("calibre.delete.cleanup_failed"),
        });
    }
    update(
        owner,
        value.serial,
        Phase::Cleaning,
        Some(receipt.clone()),
        None,
    );
    let saved = receipt.clone();
    if !matches!(
        tokio::task::spawn_blocking(move || writer::deletion::cleanup(&saved)).await,
        Ok(Ok(_))
    ) {
        return Err(Failed {
            phase: Phase::CleanupFailed,
            receipt: Some(receipt),
            message: crate::i18n::tr("calibre.delete.cleanup_failed"),
        });
    }
    Ok(())
}

async fn run(value: Record, owner: &mut Owner) {
    #[cfg(feature = "perf_metrics")]
    let started = std::time::Instant::now();
    let receipt = if let Some(receipt) = value
        .receipt
        .as_ref()
        .filter(|r| r.phase == Durable::Confirmed)
    {
        Ok(receipt.clone())
    } else {
        submit(&value, owner).await
    };
    let outcome = match receipt {
        Ok(receipt) => finish(&value, owner, receipt).await,
        Err(error) => Err(error),
    };
    #[cfg(feature = "perf_metrics")]
    let label = match &outcome {
        Ok(()) => "committed",
        Err(error) => match error.phase {
            Phase::Unknown => "unknown",
            Phase::CleanupFailed => "cleanup_failed",
            _ => "refused",
        },
    };
    match outcome {
        Ok(()) => {
            owner
                .recent
                .with_mut(|rows| rows.retain(|row| row.path != value.logical));
            owner.record.set(None);
            owner.shown.set(false);
            if value.receipt.is_some() || *owner.recovery.peek() == super::Recovery::Failed {
                consume_context::<super::Control>().retry_recovery.call(());
            }
        }
        Err(error) => {
            let retired = value.receipt.is_some() && error.receipt.is_none();
            if error.receipt.is_some() {
                owner.pending.set(true);
            }
            update(
                owner,
                value.serial,
                error.phase,
                error.receipt,
                Some(error.message),
            );
            if retired {
                consume_context::<super::Control>().retry_recovery.call(());
            }
        }
    }
    owner.deleting.set(None);
    #[cfg(feature = "perf_metrics")]
    crate::perf_metrics::record(crate::perf_metrics::Event::LibraryDeletion {
        phase: "calibre_operation",
        outcome: label,
        duration_us: started.elapsed().as_micros(),
    });
}
