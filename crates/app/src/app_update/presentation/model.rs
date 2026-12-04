//! Project verified metadata and native phases into one truthful dialog frame.

use crate::app_update::{
    check::Status,
    coordinator::view::View,
    download::State as DownloadState,
    error::Error,
    identity::InstalledIdentity,
    install::Target,
    journal::{operation::Operation, phase::Phase, Journal},
    state::candidate::Candidate,
    transaction::{Intent, ViewState},
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub(in crate::app_update) enum Action {
    Later(String),
    CloseCheck(u64),
    HideRecovery(u64),
    HideOperation(u64, u64),
    Recheck,
    Native(Intent),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(in crate::app_update) struct Button {
    pub label: &'static str,
    pub action: Action,
    pub primary: bool,
}

impl Button {
    /// A changed artifact receives a new control, not a reused callback for an old tap.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(in crate::app_update) fn key(&self) -> String {
        match &self.action {
            Action::Native(Intent::Accept {
                revision,
                candidate,
            }) => format!("accept-{revision}-{}", artifact_key(candidate)),
            Action::Native(
                Intent::Cancel {
                    revision,
                    id,
                    generation,
                }
                | Intent::Retire {
                    revision,
                    id,
                    generation,
                }
                | Intent::OpenSourceSettings {
                    revision,
                    id,
                    generation,
                },
            ) => format!("{}-{revision}-{id}-{generation}", self.label),
            Action::Native(Intent::Install(target) | Intent::OpenInstallConfirmation(target)) => {
                format!(
                    "{}-{}-{}-{}",
                    self.label, target.revision, target.id, target.generation
                )
            }
            _ => self.label.to_owned(),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(in crate::app_update) enum Content {
    Notes(String),
    Status {
        label: &'static str,
        progress: bool,
        recent: bool,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(in crate::app_update) struct Frame {
    /// A new artifact replaces the lease; phase changes of this artifact retain it.
    pub subject: Option<String>,
    pub title: &'static str,
    pub version: Option<String>,
    pub installed: Option<String>,
    pub size: Option<u64>,
    /// Real transferred bytes for this frame; `None` renders no percentage.
    pub progress_bytes: Option<u64>,
    pub content: Content,
    pub hint: Option<&'static str>,
    pub issue: Option<&'static str>,
    /// A manual check result never replaces the accepted operation's phase.
    pub check_notice: Option<(&'static str, bool)>,
    pub dismiss: Option<(&'static str, Action)>,
    pub extra: Option<Button>,
    /// A separate explicit action, without changing Hide/Back or cancellation.
    pub primary_action: Option<Button>,
}

#[derive(Clone, Copy, Default)]
pub(super) struct Hidden {
    pub check: Option<u64>,
    pub recovery: Option<u64>,
    pub operation: Option<(u64, u64)>,
}

pub(super) fn project(
    check: &View,
    native: &ViewState,
    installed: Option<&InstalledIdentity>,
    hidden: Hidden,
    later: bool,
    local_error: Option<Error>,
) -> Option<Frame> {
    let mut frame = Frame {
        subject: None,
        title: "app_update.operation_title",
        version: None,
        installed: installed.map(|app| app.version_name.clone()),
        size: None,
        progress_bytes: None,
        content: status("app_update.reading_status", true),
        hint: None,
        issue: None,
        check_notice: None,
        dismiss: None,
        extra: None,
        primary_action: None,
    };
    let journal = native
        .journal
        .as_ref()
        .and_then(|value| value.as_ref().ok());
    let error = local_error.or(native.error);
    if let Some((journal, operation)) =
        journal.and_then(|body| body.operation.as_ref().map(|operation| (body, operation)))
    {
        let token = (operation.generation, check.manual_sequence);
        if !native.install_blocked()
            && (hidden.operation == Some(token)
                || (operation.phase == Phase::Permission
                    && check.manual_sequence == 0
                    && native.presented_generation != Some(operation.generation)))
        {
            return None;
        }
        show_operation(&mut frame, journal, operation, installed, token, native);
        frame.check_notice = manual_notice(check);
    } else if let Some(Intent::Accept { candidate, .. }) = &native.pending {
        frame.subject = Some(artifact_key(candidate));
        frame.version = Some(candidate.tag.clone());
        frame.size = Some(candidate.size);
    } else if native.reconcile {
        if hidden.recovery == Some(check.manual_sequence) {
            return None;
        }
        frame.dismiss = Some((
            "app_update.hide",
            Action::HideRecovery(check.manual_sequence),
        ));
        show_recovery(&mut frame, native.error);
    } else if let Some(cache) = &check.offer {
        frame.subject = Some(artifact_key(&cache.candidate));
        frame.title = "app_update.offer_title";
        frame.version = Some(cache.candidate.tag.clone());
        frame.size = Some(cache.candidate.size);
        frame.content = Content::Notes(cache.notes.clone());
        frame.hint = Some("app_update.android_notice");
        frame.issue = check.command_error.map(error_label);
        if later {
            frame.content = status("app_update.saving_later", true);
        } else {
            frame.dismiss = Some((
                "app_update.later",
                Action::Later(cache.candidate.tag.clone()),
            ));
        }
        if !later && journal.is_none() {
            frame.issue = Some("app_update.journal_unavailable");
            frame.extra = Some(reconcile_button());
        } else if !check.busy && !later {
            frame.extra = journal.map(|body| Button {
                label: "app_update.download_install",
                primary: true,
                action: Action::Native(Intent::Accept {
                    revision: body.revision,
                    candidate: cache.candidate.clone(),
                }),
            });
        }
    } else if check.manual && hidden.check != Some(check.manual_sequence) {
        show_feedback(&mut frame, check)?;
    } else {
        return None;
    }
    if let Some(pending) = &native.pending {
        let phase = journal
            .and_then(|body| body.operation.as_ref())
            .map(|operation| operation.phase);
        show_pending(&mut frame, pending, phase);
    } else if frame.issue.is_none() && !native.reconcile {
        frame.issue = error.map(error_label);
    }
    Some(frame)
}

fn show_pending(frame: &mut Frame, pending: &Intent, phase: Option<Phase>) {
    frame.content = status(
        match pending {
            Intent::Accept { .. } => "app_update.saving_consent",
            Intent::OpenSourceSettings { .. } => "app_update.opening_source_settings",
            Intent::Cancel { .. } => "app_update.cancelling",
            Intent::Install(_) if phase == Some(Phase::Checkpointing) => {
                frame.dismiss = None;
                "app_update.checkpointing"
            }
            Intent::Install(_) => "app_update.staging",
            Intent::OpenInstallConfirmation(_) => "app_update.opening_confirmation",
            Intent::Retire { .. } | Intent::Reconcile => "app_update.reading_status",
        },
        true,
    );
    frame.extra = None;
    frame.primary_action = None;
    frame.progress_bytes = None;
}

fn show_operation(
    frame: &mut Frame,
    journal: &Journal,
    operation: &Operation,
    installed: Option<&InstalledIdentity>,
    (generation, sequence): (u64, u64),
    native: &ViewState,
) {
    frame.subject = Some(artifact_key(&operation.candidate));
    frame.version = Some(operation.candidate.tag.clone());
    frame.size = Some(operation.candidate.size);
    frame.dismiss = (!native.install_blocked()).then_some((
        if operation.phase.terminal() {
            "common.close"
        } else {
            "app_update.hide"
        },
        Action::HideOperation(generation, sequence),
    ));
    let phase = if operation.phase == Phase::Installed
        && installed
            .is_none_or(|app| !crate::app_update::recovery::installed_covers(app, operation))
    {
        Phase::Unknown
    } else {
        operation.phase
    };
    frame.content = if phase == Phase::Installed
        && operation
            .receipt
            .as_ref()
            .is_some_and(|receipt| receipt.outcome == "already_installed")
    {
        status("app_update.already_installed", false)
    } else {
        phase_status(phase)
    };
    if phase == Phase::Unknown
        && operation.session_boot_count.is_some()
        && !operation.install_success_reported
    {
        frame.hint = Some("app_update.install_recovery");
    } else if matches!(
        phase,
        Phase::Committing | Phase::Confirmation | Phase::Unknown
    ) {
        frame.hint = Some("app_update.reopen_notice");
    } else if phase == Phase::Enqueueing && operation.enqueue_boot_count.is_some() {
        frame.hint = Some("app_update.enqueue_recovery");
    } else if phase == Phase::Downloading {
        if let Some(sample) = native.progress {
            frame.progress_bytes = sample.bytes;
            frame.content = status(
                transfer_label(sample.state),
                sample.bytes.is_some() || sample.state == DownloadState::Running,
            );
        }
    } else if phase == Phase::Failed {
        if let Some(receipt) = &operation.receipt {
            frame.content = status(operation_failure_label(&receipt.outcome), false);
        }
    }
    operation_buttons(
        frame,
        Target::selected(journal, operation),
        phase,
        installed,
        native,
    );
}

fn operation_buttons(
    frame: &mut Frame,
    target: Target,
    phase: Phase,
    installed: Option<&InstalledIdentity>,
    native: &ViewState,
) {
    if native.reconcile {
        show_recovery(frame, native.error);
        return;
    }
    let precommit = matches!(phase, Phase::Ready | Phase::Checkpointing);
    if (phase == Phase::Permission
        || (precommit && native.error == Some(Error::InstallSourceBlocked)))
        && installed.is_some_and(|app| app.runtime_sdk >= 26)
    {
        frame.hint = Some("app_update.source_settings_notice");
        frame.primary_action = Some(Button {
            label: "app_update.source_settings",
            primary: true,
            action: Action::Native(Intent::OpenSourceSettings {
                revision: target.revision,
                id: target.id.clone(),
                generation: target.generation,
            }),
        });
    } else if precommit {
        frame.primary_action = Some(Button {
            label: if phase == Phase::Ready {
                "app_update.install_now"
            } else {
                "app_update.continue_install"
            },
            primary: true,
            action: Action::Native(Intent::Install(target.clone())),
        });
    } else if phase == Phase::Confirmation {
        frame.primary_action = Some(Button {
            label: "app_update.open_confirmation",
            primary: true,
            action: Action::Native(Intent::OpenInstallConfirmation(target.clone())),
        });
    }
    let Target {
        revision,
        id,
        generation,
    } = target;
    if matches!(
        phase,
        Phase::Enqueueing
            | Phase::CreatingSession
            | Phase::Staging
            | Phase::Confirmation
            | Phase::Unknown
    ) {
        frame.extra = Some(reconcile_button());
    } else if phase.can_cancel() {
        frame.extra = Some(Button {
            label: "app_update.cancel",
            primary: false,
            action: Action::Native(Intent::Cancel {
                revision,
                id,
                generation,
            }),
        });
    } else if phase.terminal() {
        frame.extra = Some(Button {
            label: if phase == Phase::Installed {
                "app_update.finish_update"
            } else {
                "app_update.retry_cancelled"
            },
            primary: true,
            action: Action::Native(Intent::Retire {
                revision,
                id,
                generation,
            }),
        });
    }
}

fn show_feedback(frame: &mut Frame, check: &View) -> Option<()> {
    frame.title = "app_update.check_title";
    frame.dismiss = Some(("common.close", Action::CloseCheck(check.manual_sequence)));
    if let Some(error) = check.command_error {
        frame.content = status(error_label(error), false);
    } else if check.busy {
        frame.content = status("app_update.checking", true);
    } else {
        let result = check.result?;
        if result == Ok(Status::Newer) {
            return None;
        }
        let label = result_label(result);
        frame.content = Content::Status {
            label,
            progress: false,
            recent: check.recent,
        };
        if matches!(
            result,
            Err(Error::Network | Error::Timeout | Error::Worker) | Ok(Status::Unavailable)
        ) {
            frame.extra = Some(Button {
                label: "app_update.recheck",
                action: Action::Recheck,
                primary: true,
            });
        }
    }
    Some(())
}

fn manual_notice(check: &View) -> Option<(&'static str, bool)> {
    if !check.manual {
        return None;
    }
    if let Some(error) = check.command_error {
        return Some((error_label(error), false));
    }
    if check.busy {
        return Some(("app_update.checking", false));
    }
    check
        .result
        .map(|result| (result_label(result), check.recent))
}

ebook_engine::traceable_const! {
#[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument(skip_all))]
fn result_label(result: Result<Status, Error>) -> &'static str {
    match result {
        Ok(Status::Current) => "app_update.current",
        Ok(Status::Unavailable) => "app_update.unavailable",
        Ok(Status::Throttled) => "app_update.throttled",
        Ok(Status::Newer) => "app_update.selection_preserved",
        Err(error) => error_label(error),
    }
}
}

fn show_recovery(frame: &mut Frame, error: Option<Error>) {
    if error == Some(Error::PersistenceUncertain) {
        frame.content = status("app_update.restart_status", false);
    } else {
        frame.content = status("app_update.uncertain", false);
        frame.extra = Some(reconcile_button());
        if matches!(
            error,
            Some(Error::DownloadMismatch | Error::Busy | Error::SourceCheckUnavailable)
        ) {
            frame.issue = error.map(error_label);
        }
    }
}

fn artifact_key(candidate: &Candidate) -> String {
    format!(
        "{}-{}-{}-{}-{}",
        candidate.release_id,
        candidate.asset_id,
        candidate.version_code,
        candidate.size,
        candidate.sha256
    )
}

const fn status(label: &'static str, progress: bool) -> Content {
    Content::Status {
        label,
        progress,
        recent: false,
    }
}

const fn reconcile_button() -> Button {
    Button {
        label: "app_update.reconcile",
        primary: true,
        action: Action::Native(Intent::Reconcile),
    }
}

const fn phase_status(phase: Phase) -> Content {
    let (label, progressing) = match phase {
        Phase::Accepted => ("app_update.accepted", false),
        Phase::Permission => ("app_update.permission", false),
        Phase::Enqueueing => ("app_update.enqueueing", false),
        Phase::Downloading => ("app_update.downloading", true),
        Phase::Downloaded => ("app_update.downloaded", false),
        Phase::CancellingDownload => ("app_update.cancelling", true),
        Phase::Verifying => ("app_update.verifying", true),
        Phase::Ready => ("app_update.ready", false),
        Phase::CreatingSession => ("app_update.creating_session", true),
        Phase::Staging => ("app_update.staging", true),
        Phase::Checkpointing => ("app_update.install_prepared", false),
        Phase::Committing => ("app_update.committing", false),
        Phase::Confirmation => ("app_update.confirmation", false),
        Phase::Unknown => ("app_update.unknown", false),
        Phase::Installed => ("app_update.installed", false),
        Phase::Cancelled => ("app_update.cancelled", false),
        Phase::Failed => ("app_update.failed", false),
    };
    status(label, progressing)
}

const fn transfer_label(state: DownloadState) -> &'static str {
    match state {
        DownloadState::Queued => "app_update.download_queued",
        DownloadState::Running => "app_update.download_running",
        DownloadState::Network => "app_update.download_network",
        DownloadState::Unmetered => "app_update.download_unmetered",
        DownloadState::Retry => "app_update.download_retry",
        DownloadState::Paused => "app_update.download_paused",
    }
}

fn operation_failure_label(outcome: &str) -> &'static str {
    match outcome {
        "download_space" => "app_update.download_space",
        "download_missing" => "app_update.download_missing",
        "download_size" | "verification_size" => "app_update.download_size_mismatch",
        "download_obsolete" | "verification_obsolete" => "app_update.stale",
        "download_failed" => "app_update.download_failed",
        "storage_failed" => "app_update.download_storage",
        "verification_failed" => "app_update.archive_invalid",
        "verification_source" => "app_update.archive_source",
        "verification_digest" => "app_update.archive_digest",
        "verification_package" => "app_update.archive_package",
        "verification_version" => "app_update.archive_version",
        "verification_sdk" => "app_update.archive_sdk",
        "verification_abi" => "app_update.archive_abi",
        "verification_signer" => "app_update.archive_signer",
        "verification_storage" => "app_update.archive_storage",
        "install_blocked" => "app_update.install_blocked",
        "install_space" => "app_update.install_space",
        "install_incompatible" => "app_update.install_incompatible",
        "install_conflict" => "app_update.install_conflict",
        "install_interrupted" => "app_update.install_interrupted",
        _ => "app_update.failed",
    }
}

ebook_engine::traceable_const! {
/// Localized error category shared by the popup and the Settings surface.
#[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument(skip_all))]
pub(in crate::app_update) fn error_label(error: Error) -> &'static str {
    match error {
        Error::Network => "app_update.network",
        Error::Timeout => "app_update.timeout",
        Error::InvalidRelease
        | Error::InvalidResponse
        | Error::ResponseTooLarge
        | Error::RedirectRejected => "app_update.invalid_release",
        Error::StaleRelease => "app_update.stale",
        Error::RepeatLimited => "app_update.repeat_limited",
        Error::Busy => "app_update.busy",
        Error::NotReady => "app_update.not_ready",
        Error::Conflict => "app_update.changed",
        Error::DownloadMismatch => "app_update.download_identity_mismatch",
        Error::SourceSettingsUnavailable => "app_update.source_settings_unavailable",
        Error::SourceSettingsUnconfirmed => "app_update.source_settings_unconfirmed",
        Error::SourceCheckUnavailable => "app_update.source_check_unavailable",
        Error::CheckpointRejected => "app_update.checkpoint_rejected",
        Error::InstallForeground => "app_update.install_foreground",
        Error::InstallSourceBlocked => "app_update.install_source_blocked",
        Error::InstallSessionUnavailable => "app_update.install_session_unavailable",
        Error::InstallArtifactChanged => "app_update.install_artifact_changed",
        Error::InstallConfirmationUnavailable => "app_update.install_confirmation_unavailable",
        Error::InstallConfirmationUnconfirmed => "app_update.install_confirmation_unconfirmed",
        _ => "app_update.check_error",
    }
}
}
