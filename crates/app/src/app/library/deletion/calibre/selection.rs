//! Fresh confirmation capture and strictly read-only reconciliation.
use super::{current, scope_for, Durable, Locator, Owner, Phase, Record, Recovery, Target};
use dioxus::prelude::*;

pub(super) fn install(owner: &Owner) -> Callback<String> {
    let Owner {
        mut record,
        mut shown,
        mut serial,
        cfg,
        recovery,
        recovering,
        ..
    } = *owner;
    let select = use_callback(move |path: String| {
        if *recovering.peek() || *recovery.peek() != Recovery::Ready {
            shown.set(true);
            return;
        }
        if record.peek().as_ref().is_some_and(|value| {
            value.phase.busy() || (value.receipt.is_some() && value.logical == path)
        }) {
            shown.set(true);
            return;
        }
        let next = serial.peek().wrapping_add(1);
        serial.set(next);
        let token = serial();
        shown.set(true);
        let logical = Locator::parse(&path).map_or_else(|_| path.clone(), |key| key.logical);
        record.set(Some(Record {
            serial: token,
            logical: logical.clone(),
            target: None,
            receipt: None,
            phase: Phase::Inspecting,
            error: None,
        }));
        spawn(async move {
            let key = logical.clone();
            let pending = tokio::task::spawn_blocking(move || {
                crate::history::calibre::deletion::pending()
                    .map(|rows| rows.into_iter().find(|receipt| receipt.logical == key))
            })
            .await;
            match pending {
                Ok(Ok(None)) => {}
                other => {
                    record.with_mut(|slot| {
                        if let Some(value) = slot.as_mut().filter(|value| value.serial == token) {
                            if let Ok(Ok(Some(receipt))) = other {
                                value.phase = if receipt.phase == Durable::Confirmed {
                                    Phase::CleanupFailed
                                } else {
                                    Phase::Unknown
                                };
                                value.receipt = Some(receipt);
                            } else {
                                value.phase = Phase::Refused;
                                value.error =
                                    Some(crate::i18n::tr("calibre.delete.recovery_failed"));
                            }
                        }
                    });
                    return;
                }
            }
            let result = match scope_for(&logical, cfg) {
                Ok(scope) => {
                    let check = scope.clone();
                    Target::capture(&logical, scope, || current(&check, cfg)).await
                }
                Err(error) => Err(error),
            };
            record.with_mut(|slot| {
                if let Some(value) = slot.as_mut().filter(|value| value.serial == token) {
                    match result {
                        Ok(target) => {
                            value.target = Some(target);
                            value.phase = Phase::Ready;
                        }
                        Err(error) => {
                            value.error = Some(error.message());
                            value.phase = Phase::Refused;
                        }
                    }
                }
            });
        });
    });

    select
}

pub(super) fn check(owner: &Owner) -> Callback<()> {
    let Owner {
        mut record,
        cfg,
        recovering,
        ..
    } = *owner;
    let check = use_callback(move |()| {
        if *recovering.peek() {
            return;
        }
        let Some(value) = record.peek().clone().filter(|value| !value.phase.busy()) else {
            return;
        };
        if value
            .receipt
            .as_ref()
            .is_some_and(|r| r.phase == Durable::Confirmed)
        {
            return;
        }
        let token = value.serial;
        record.with_mut(|slot| {
            if let Some(value) = slot {
                value.phase = Phase::Checking;
                value.error = None;
            }
        });
        spawn(async move {
            let result = match scope_for(&value.logical, cfg) {
                Ok(scope) => {
                    let captured = scope.clone();
                    if let Some(target) = value
                        .target
                        .as_ref()
                        .filter(|target| target.scope() == &scope)
                    {
                        target.check(|| current(&captured, cfg)).await
                    } else {
                        Target::capture(&value.logical, scope, || current(&captured, cfg)).await
                    }
                }
                Err(error) => Err(error),
            };
            record.with_mut(|slot| {
                if let Some(value) = slot.as_mut().filter(|v| v.serial == token) {
                    match result {
                        Ok(target) => {
                            value.target = Some(target);
                            value.phase = Phase::Ready;
                        }
                        Err(error) => {
                            value.error = Some(error.message());
                            value.phase = Phase::Unknown;
                        }
                    }
                }
            });
        });
    });

    check
}
