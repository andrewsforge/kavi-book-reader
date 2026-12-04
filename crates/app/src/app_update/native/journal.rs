//! Typed JNI arguments for the native consent and system job owner.

use crate::app_update::{
    checkpoint::Witness, continuation::Notice, error::Error, install::Target,
    state::candidate::Candidate,
};
use jni::{
    objects::{JClass, JObject, JValue},
    JNIEnv,
};
use std::time::Instant;

/// Bounded, revision-qualified commands for the native journal owner.
pub(in crate::app_update) enum JournalCommand {
    /// Resolve uncertain state without replaying an install or download.
    ReconcileInstall,
    /// Advance or sample the accepted download identified by this revision.
    ObserveDownload { revision: u64 },
    /// Prepare and verify the fixed private artifact for this revision.
    VerifyDownload { revision: u64 },
    /// Prepare a session without an authorization to commit it.
    StageInstall(Target),
    /// Submit only the session covered by the still-current checkpoint acknowledgement.
    CommitInstall(Target, Witness),
    /// Open the genuine system continuation of the selected session in the foreground.
    OpenInstallConfirmation(Target),
    /// Open system source settings only for the selected consent.
    OpenSourceSettings {
        revision: u64,
        id: String,
        generation: u64,
    },
    /// Record explicit consent for the exact typed artifact displayed to the user.
    Accept {
        revision: u64,
        candidate: Candidate,
        notice: Box<Notice>,
    },
    /// Cancel only the selected operation and its owned download, if any.
    Cancel {
        revision: u64,
        id: String,
        generation: u64,
    },
    /// Acknowledge the exact terminal consent before another attempt can be selected.
    Retire {
        revision: u64,
        id: String,
        generation: u64,
    },
}

/// Pass one known method and bounded arguments to the private Android bridge.
///
/// # Errors
/// Reports a malformed command or unavailable bridge without returning JNI exception text.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) fn call<'local>(
    env: &mut JNIEnv<'local>,
    class: &JClass<'local>,
    context: &JObject<'_>,
    command: &JournalCommand,
    deadline: Instant,
) -> Result<JObject<'local>, Error> {
    let (method, revision, id, generation) = match command {
        JournalCommand::ReconcileInstall => {
            return Ok(env
                .call_static_method(
                    class,
                    "reconcileInstall",
                    "(Landroid/content/Context;)Ljava/lang/String;",
                    &[JValue::Object(context)],
                )?
                .l()?);
        }
        JournalCommand::ObserveDownload { revision }
        | JournalCommand::VerifyDownload { revision } => {
            let revision = i64::try_from(*revision).map_err(|_| Error::InvalidState)?;
            let method = if matches!(command, JournalCommand::VerifyDownload { .. }) {
                "verifyDownload"
            } else {
                "observeDownload"
            };
            return Ok(env
                .call_static_method(
                    class,
                    method,
                    "(Landroid/content/Context;J)Ljava/lang/String;",
                    &[JValue::Object(context), JValue::Long(revision)],
                )?
                .l()?);
        }
        JournalCommand::Accept {
            revision,
            candidate,
            notice,
        } => {
            return accept(env, class, context, *revision, candidate, notice);
        }
        JournalCommand::Cancel {
            revision,
            id,
            generation,
        } => ("cancel", *revision, id, *generation),
        JournalCommand::Retire {
            revision,
            id,
            generation,
        } => ("retire", *revision, id, *generation),
        JournalCommand::OpenSourceSettings {
            revision,
            id,
            generation,
        } => ("openSourceSettings", *revision, id, *generation),
        JournalCommand::StageInstall(target) => (
            "stageInstall",
            target.revision,
            &target.id,
            target.generation,
        ),
        JournalCommand::CommitInstall(target, _) => (
            "commitInstall",
            target.revision,
            &target.id,
            target.generation,
        ),
        JournalCommand::OpenInstallConfirmation(target) => (
            "openInstallConfirmation",
            target.revision,
            &target.id,
            target.generation,
        ),
    };
    let revision = i64::try_from(revision).map_err(|_| Error::InvalidState)?;
    let generation = i64::try_from(generation).map_err(|_| Error::InvalidState)?;
    let id = env.new_string(id)?;
    let args = [
        JValue::Object(context),
        JValue::Long(revision),
        JValue::Object(&id),
        JValue::Long(generation),
    ];
    if let JournalCommand::CommitInstall(_, witness) = command {
        return submit_commit(env, class, args, witness, deadline);
    }
    Ok(env
        .call_static_method(
            class,
            method,
            "(Landroid/content/Context;JLjava/lang/String;J)Ljava/lang/String;",
            &args,
        )?
        .l()?)
}

fn accept<'local>(
    env: &mut JNIEnv<'local>,
    class: &JClass<'local>,
    context: &JObject<'_>,
    revision: u64,
    candidate: &Candidate,
    notice: &Notice,
) -> Result<JObject<'local>, Error> {
    candidate.validate()?;
    let revision = i64::try_from(revision).map_err(|_| Error::InvalidState)?;
    let text = serde_json::to_string(candidate).map_err(|_| Error::InvalidState)?;
    let candidate = env.new_string(text)?;
    let notice = env.new_string(serde_json::to_string(notice).unwrap_or_default())?;
    Ok(env
        .call_static_method(
            class,
            "accept",
            "(Landroid/content/Context;JLjava/lang/String;Ljava/lang/String;)Ljava/lang/String;",
            &[
                JValue::Object(context),
                JValue::Long(revision),
                JValue::Object(&candidate),
                JValue::Object(&notice),
            ],
        )?
        .l()?)
}

fn submit_commit<'local>(
    env: &mut JNIEnv<'local>,
    class: &JClass<'local>,
    args: [JValue<'_, '_>; 4],
    witness: &Witness,
    deadline: Instant,
) -> Result<JObject<'local>, Error> {
    let focus = env
        .call_static_method(class, "focusedReaderKey", "()Ljava/lang/Object;", &[])?
        .l()?;
    if focus.is_null() {
        return Err(Error::InstallForeground);
    }
    if !witness.current() {
        return Err(Error::CheckpointRejected);
    }
    let remaining = deadline
        .saturating_duration_since(Instant::now())
        .as_millis();
    let budget = i64::try_from(remaining.min(2000)).map_err(|_| Error::InvalidState)?;
    if budget == 0 {
        return Err(Error::CheckpointRejected);
    }
    Ok(env
        .call_static_method(
            class,
            "commitInstall",
            "(Landroid/content/Context;JLjava/lang/String;JJLjava/lang/Object;)Ljava/lang/String;",
            &[
                args[0],
                args[1],
                args[2],
                args[3],
                JValue::Long(budget),
                JValue::Object(&focus),
            ],
        )?
        .l()?)
}
