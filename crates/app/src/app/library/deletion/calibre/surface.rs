//! Root-owned presentation of a Calibre operation, independent of the library sheet.

use super::{Control, Durable, Locator, Phase, Record, Recovery};
use crate::{
    i18n::tr,
    library_view::deletion::{Confirmation, Dialog},
};
use dioxus::prelude::*;

/// Render the retained operation or a library entry to its pending durable result.
#[component]
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(in crate::app) fn Surface(library_open: ReadSignal<bool>) -> Element {
    let mut control = use_context::<Control>();
    let primary = use_callback(move |()| {
        if *control.recovering.peek() {
            return;
        }
        let read = control.record.peek().clone();
        match read {
            Some(value) if value.phase == Phase::CleanupFailed || value.phase == Phase::Ready => {
                control.confirm.call(());
            }
            Some(value)
                if value.phase == Phase::Unknown
                    || (value.phase == Phase::Refused && value.receipt.is_some()) =>
            {
                control.check.call(());
            }
            Some(value) if value.phase == Phase::Refused => control.select.call(value.logical),
            None => control.retry_recovery.call(()),
            _ => {}
        }
    });
    if !(control.shown)() {
        let pending = (control.pending)() || (control.recovery_error)().is_some();
        return rsx! {
            if library_open() && pending {
                div { class: "lib-delete-pending", role: "status",
                    button { class: "set-btn", onclick: move |_| {
                        control.shown.set(true);
                        if control.record.peek().is_none() { control.retry_recovery.call(()); }
                    }, {tr("calibre.delete.pending")} }
                }
            }
        };
    }
    let recovering = (control.recovering)();
    let data = (control.record)().map_or_else(
        || {
            let waiting = recovering || (control.recovery)() == Recovery::Loading;
            Dialog {
                title: None,
                path: String::new(),
                warning: tr("calibre.delete.recovery"),
                status: waiting.then(|| tr("common.loading")),
                busy: waiting,
                ready: !waiting,
                confirm: tr("calibre.delete.retry_cleanup"),
                cancel: tr("common.close"),
                error: (control.recovery_error)().map(|_| tr("calibre.delete.recovery_failed")),
            }
        },
        |record| present(&record, recovering),
    );
    rsx! { Confirmation { data, on_confirm: primary, on_cancel: control.dismiss } }
}

fn present(record: &Record, recovering: bool) -> Dialog {
    let confirmed = record
        .receipt
        .as_ref()
        .is_some_and(|r| r.phase == Durable::Confirmed);
    let unresolved = record.receipt.is_some() && !confirmed;
    let checking = record.phase == Phase::Unknown || (record.phase == Phase::Refused && unresolved);
    let title = record
        .target
        .as_ref()
        .map(|t| t.record().card.title.clone())
        .or_else(|| record.receipt.as_ref().map(|r| r.title.clone()));
    let path = Locator::parse(&record.logical).map_or_else(
        |_| String::new(),
        |key| {
            let base = key.source.base();
            let (scheme, endpoint) = base.split_once("://").unwrap_or(("", base));
            format!(
                "{} · {} / {}",
                scheme.to_ascii_uppercase(),
                endpoint.trim_end_matches('/'),
                key.source.library()
            )
        },
    );
    let status = match record.phase {
        Phase::Inspecting | Phase::Checking => Some(tr("calibre.delete.checking")),
        Phase::Sending | Phase::Confirming | Phase::Cleaning => Some(tr("lib.delete.busy")),
        Phase::Ready if unresolved => Some(tr("calibre.delete.present")),
        _ => None,
    };
    Dialog {
        title,
        path,
        warning: tr(if confirmed {
            "calibre.delete.confirmed"
        } else if checking {
            "calibre.delete.unknown"
        } else {
            "calibre.delete.warning"
        }),
        status,
        busy: recovering
            || matches!(
                record.phase,
                Phase::Sending | Phase::Confirming | Phase::Cleaning
            ),
        ready: !record.phase.busy(),
        confirm: tr(if confirmed {
            "calibre.delete.retry_cleanup"
        } else if checking {
            "calibre.delete.check"
        } else if record.phase == Phase::Refused {
            "calibre.retry"
        } else {
            "lib.delete.confirm"
        }),
        cancel: tr(
            if confirmed || unresolved || record.phase == Phase::Refused {
                "common.close"
            } else {
                "lib.delete.cancel"
            },
        ),
        error: record.error.clone(),
    }
}
