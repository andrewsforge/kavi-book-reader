//! App-owned confirmed removal; modal lifetime never owns destructive work.

pub(in crate::app) mod calibre;

use super::State;
use crate::{
    library::{
        self,
        delete::{Error, Phase, Target},
    },
    library_view, settings,
};
use dioxus::prelude::*;

#[derive(Clone)]
struct Record {
    serial: u64,
    path: String,
    target: Option<Target>,
    phase: Phase,
    error: Option<Error>,
}

/// Presentation and callbacks all retain the App's owning scope.
#[derive(Clone, Copy, PartialEq)]
pub(in crate::app) struct Control {
    record: Signal<Option<Record>>,
    shown: Signal<bool>,
    pub select: Callback<String>,
    pub confirm: Callback<()>,
    pub dismiss: Callback<()>,
}

/// Subscribe only the modal surface to phase changes, not the full shelf renderer.
#[component]
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(in crate::app) fn Surface(control: Control) -> Element {
    rsx! {
        if let Some(data) = control.dialog() {
            library_view::deletion::Confirmation {
                data, on_confirm: control.confirm, on_cancel: control.dismiss,
            }
        }
    }
}

impl Control {
    /// Present the captured operation without transferring its owning lifetime.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn dialog(self) -> Option<library_view::deletion::Dialog> {
        if !(self.shown)() {
            return None;
        }
        (self.record)().map(|record| library_view::deletion::Dialog {
            title: None,
            path: record.path,
            busy: record.phase.busy(),
            ready: record.phase != Phase::Inspecting
                && (record.target.is_some() || record.error.is_some()),
            warning: crate::i18n::tr(
                if record.phase.gone()
                    || record
                        .target
                        .as_ref()
                        .is_some_and(|target| target.snapshot == library::delete::Snapshot::Absent)
                {
                    "lib.delete.gone"
                } else {
                    "lib.delete.warning"
                },
            ),
            status: if record.phase == Phase::Inspecting {
                Some(crate::i18n::tr("lib.delete.checking"))
            } else if record.phase.busy() {
                Some(crate::i18n::tr("lib.delete.busy"))
            } else {
                None
            },
            confirm: crate::i18n::tr(if record.error.is_some() || record.phase.gone() {
                "lib.delete.retry"
            } else {
                "lib.delete.confirm"
            }),
            cancel: crate::i18n::tr(if record.phase.locked() {
                "common.close"
            } else {
                "lib.delete.cancel"
            }),
            error: record.error.as_ref().map(|error| {
                if record.phase == Phase::SourceFailed && matches!(error, Error::Storage(_)) {
                    crate::i18n::tr("lib.delete.catalog_failed")
                } else {
                    error.message()
                }
            }),
        })
    }
}

/// Install one deletion owner in App, not in a card or a conditional modal.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(in crate::app) fn install(
    state: &State,
    cfg: Signal<settings::Settings>,
    cancel_path: Callback<String>,
) -> Control {
    let remote = calibre::install(state, cfg, cancel_path);
    let mut record = use_signal(|| None::<Record>);
    let mut shown = use_signal(|| false);
    let serial = use_signal(|| 0_u64);
    let physical_select = use_selection(state, cfg, record, serial, shown);
    let select = use_callback(move |path: String| {
        if crate::library::backend::calibre::is_locator(&path) {
            remote.select.call(path);
        } else {
            physical_select.call(path);
        }
    });
    let confirm = use_confirmation(state, cfg, cancel_path, record, select);
    let dismiss = use_callback(move |()| {
        if record
            .peek()
            .as_ref()
            .is_some_and(|value| value.phase.busy())
        {
            return;
        }
        shown.set(false);
        if !record
            .peek()
            .as_ref()
            .is_some_and(|value| value.phase.locked())
        {
            record.set(None);
        }
    });
    Control {
        record,
        shown,
        select,
        confirm,
        dismiss,
    }
}

fn use_selection(
    state: &State,
    cfg: Signal<settings::Settings>,
    mut record: Signal<Option<Record>>,
    mut serial: Signal<u64>,
    mut shown: Signal<bool>,
) -> Callback<String> {
    let state = *state;
    let select = use_callback(move |path: String| {
        if record
            .peek()
            .as_ref()
            .is_some_and(|value| value.phase.locked())
        {
            shown.set(true);
            return;
        }
        let entry = state
            .books
            .peek()
            .iter()
            .chain(state.recent.peek().iter())
            .find(|entry| entry.path == path)
            .cloned();
        let Some(entry) = entry else {
            return;
        };
        let next = serial.peek().wrapping_add(1);
        serial.set(next);
        shown.set(true);
        record.set(Some(Record {
            serial: next,
            path,
            target: None,
            phase: Phase::Inspecting,
            error: None,
        }));
        let libraries = cfg.peek().libraries.clone(); // Confirmation retains this source configuration.
        spawn(async move {
            #[cfg(feature = "perf_metrics")]
            let started = std::time::Instant::now();
            let result = library::delete::capture(&entry, &libraries).await;
            #[cfg(feature = "perf_metrics")]
            observe(
                "capture",
                if result.is_ok() { "ready" } else { "failed" },
                started.elapsed(),
            );
            record.with_mut(|slot| {
                if let Some(current) = slot.as_mut().filter(|value| value.serial == next) {
                    match result {
                        Ok(target) => {
                            current.target = Some(target);
                            current.phase = Phase::Ready;
                        }
                        Err(error) => {
                            current.error = Some(error);
                            current.phase = Phase::SourceFailed;
                        }
                    }
                }
            });
        });
    });
    select
}

fn use_confirmation(
    state: &State,
    cfg: Signal<settings::Settings>,
    cancel_path: Callback<String>,
    mut record: Signal<Option<Record>>,
    select: Callback<String>,
) -> Callback<()> {
    let mut state = *state;
    let confirm = use_callback(move |()| {
        let captured = record.peek().clone();
        let Some(mut captured) =
            captured.filter(|value| !value.phase.busy() && value.phase != Phase::Inspecting)
        else {
            return;
        };
        let Some(target) = captured.target.clone() else {
            select.call(captured.path);
            return;
        };
        let already_gone = captured.phase.gone();
        if state
            .deleting
            .peek()
            .as_ref()
            .is_some_and(|path| path != &target.path)
        {
            return;
        }
        let settings = cfg.peek();
        if !already_gone && !settings.libraries.iter().any(|lib| lib.uri == target.uri) {
            record.with_mut(|slot| {
                if let Some(value) = slot {
                    value.error = Some(Error::Invalid);
                }
            });
            return;
        }
        let conflict = conflicts(&target.path, &settings, &state.scanning.peek());
        if conflict.is_some() {
            #[cfg(feature = "perf_metrics")]
            if let Some(library) = conflict {
                crate::perf_metrics::record(crate::perf_metrics::Event::LibraryGate {
                    operation: "confirm_blocked",
                    library,
                });
            }
            record.with_mut(|slot| {
                if let Some(value) = slot {
                    value.error = Some(Error::Busy);
                }
            });
            return;
        }
        drop(settings);
        captured.phase = if already_gone {
            Phase::Cleaning
        } else {
            Phase::Removing
        };
        captured.error = None;
        state.deleting.set(Some(target.path.clone()));
        record.set(Some(captured.clone()));
        #[cfg(feature = "perf_metrics")]
        let started = std::time::Instant::now();
        spawn(async move {
            let result = async {
                if !already_gone {
                    remove(&target).await?;
                    record.with_mut(|slot| {
                        if let Some(value) = slot
                            .as_mut()
                            .filter(|value| value.serial == captured.serial)
                        {
                            value.phase = Phase::Cleaning;
                        }
                    });
                    cancel_path.call(target.path.clone());
                }
                cleanup(&target).await
            }
            .await;
            #[cfg(feature = "perf_metrics")]
            observe(
                "finished",
                if result.is_ok() {
                    "committed"
                } else {
                    "failed"
                },
                started.elapsed(),
            );
            complete(&mut state, record, &target, result);
        });
    });
    confirm
}

fn complete(
    state: &mut State,
    mut record: Signal<Option<Record>>,
    target: &Target,
    result: Result<(), Error>,
) {
    match result {
        Ok(()) => {
            state
                .books
                .with_mut(|books| books.retain(|book| book.path != target.path));
            state
                .recent
                .with_mut(|books| books.retain(|book| book.path != target.path));
            record.set(None);
            state.deleting.set(None);
        }
        Err(error) => {
            let uncertain = error == Error::Uncertain;
            let gone = record
                .peek()
                .as_ref()
                .is_some_and(|value| value.phase.gone());
            record.with_mut(|slot| {
                if let Some(value) = slot {
                    value.phase = if gone {
                        Phase::CleanupFailed
                    } else if uncertain {
                        Phase::Uncertain
                    } else {
                        Phase::SourceFailed
                    };
                    value.error = Some(error);
                }
            });
            if !gone && !uncertain {
                state.deleting.set(None);
            }
        }
    }
}

fn conflicts(
    path: &str,
    cfg: &settings::Settings,
    scanning: &std::collections::HashSet<u32>,
) -> Option<u32> {
    cfg.libraries.iter().find_map(|lib| {
        (scanning.contains(&lib.id)
            && library::backend::uri_root(&lib.uri)
                .is_some_and(|root| library::backend::path_under(&root, path)))
        .then_some(lib.id)
    })
}

async fn remove(target: &Target) -> Result<(), Error> {
    library::delete::preflight(target).await?;
    #[cfg(feature = "perf_metrics")]
    let started = std::time::Instant::now();
    let result = library::delete::remove_source(target).await;
    #[cfg(feature = "perf_metrics")]
    observe(
        "source",
        if result.is_ok() { "gone" } else { "failed" },
        started.elapsed(),
    );
    result
}

async fn cleanup(target: &Target) -> Result<(), Error> {
    #[cfg(feature = "perf_metrics")]
    let started = std::time::Instant::now();
    let result = library::delete::cleanup(target).await;
    #[cfg(feature = "perf_metrics")]
    observe(
        "cleanup",
        if result.is_ok() {
            "committed"
        } else {
            "failed"
        },
        started.elapsed(),
    );
    result
}

#[cfg(feature = "perf_metrics")]
fn observe(phase: &'static str, outcome: &'static str, duration: std::time::Duration) {
    crate::perf_metrics::record(crate::perf_metrics::Event::LibraryDeletion {
        phase,
        outcome,
        duration_us: duration.as_micros(),
    });
}
