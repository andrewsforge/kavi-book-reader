package app.kavi.reader.update

import android.app.DownloadManager
import android.content.Context
import android.content.Intent
import android.content.pm.PackageInstaller
import android.os.Looper
import android.os.SystemClock
import android.provider.Settings
import app.kavi.reader.UiRotation
import java.util.UUID

/** The sole native writer of update consent, generations, OS IDs and receipts. */
internal object UpdateJournal {
    /** Read or initialize only this dedicated native record, on a background worker. */
    @Synchronized
    fun load(context: Context): JournalRecord {
        val application = owner(context)
        return JournalPersistence.read(application) ?: JournalRecord.empty().also {
            JournalPersistence.persist(application, null, it)
        }
    }

    /** Accept exactly one candidate; no downloader or installer is started here. */
    @Synchronized
    fun accept(context: Context, expectedRevision: Long, candidateJson: String, notice: UpdateNotice?): JournalRecord {
        val application = owner(context)
        require(expectedRevision >= 0)
        val candidate = JournalRecord.candidate(candidateJson)
        if (candidate.versionCode <= InstalledApp.read(application).versionCode) {
            throw JournalFailure("stale_release")
        }
        val before = load(application)
        if (before.revision != expectedRevision) throw JournalFailure("conflict")
        if (before.operation != null) throw JournalFailure("busy")
        val generation = increment(before.generation)
        val operation = JournalRecord.Operation(
            UUID.randomUUID().toString().replace("-", ""), generation, candidate,
            now(), JournalRecord.Phase.ACCEPTED, null, null, null, notice = notice
        )
        val after = JournalRecord(increment(before.revision), generation, operation)
        JournalPersistence.persist(application, before, after)
        return after
    }

    /** Admit a cancellation for exactly this operation before removing its owned job. */
    @Synchronized
    fun cancel(context: Context, expectedRevision: Long, operationId: String, generation: Long): JournalRecord {
        val application = owner(context)
        val before = selected(application, expectedRevision, operationId, generation)
        val operation = before.operation ?: throw JournalFailure("conflict")
        return when (operation.phase) {
            JournalRecord.Phase.ACCEPTED, JournalRecord.Phase.PERMISSION -> cancelled(application, before, operation)
            JournalRecord.Phase.DOWNLOADING, JournalRecord.Phase.DOWNLOADED,
            JournalRecord.Phase.VERIFYING, JournalRecord.Phase.READY -> {
                val pending = replace(application, before, operation.copy(phase = JournalRecord.Phase.CANCELLING_DOWNLOAD))
                finishCancellation(application, pending)
            }
            else -> throw JournalFailure("invalid_state")
        }
    }

    /** Retire an acknowledged terminal receipt only after any owned download is removed. */
    @Synchronized
    fun retire(context: Context, expectedRevision: Long, operationId: String, generation: Long): JournalRecord {
        val application = owner(context)
        val before = selected(application, expectedRevision, operationId, generation)
        val operation = before.operation ?: throw JournalFailure("conflict")
        if (!operation.phase.terminal || (operation.phase == JournalRecord.Phase.INSTALLED
                && !UpdateRecovery.covers(UpdateRecovery.installed(application), operation))) {
            throw JournalFailure("invalid_state")
        }
        if (operation.sessionId?.let { UpdateInstaller(application).owned(it) } != null) {
            throw JournalFailure("install_session_unavailable")
        }
        operation.downloadId?.let { UpdateDownload(application, operation).remove(it) }
        VerifiedArtifact(application, operation).clear()
        return replace(application, before, null)
    }

    /** A settings launch is explicit and does not change the durable accepted operation. */
    @Synchronized
    fun openSourceSettings(context: Context, expectedRevision: Long, operationId: String, generation: Long): JournalRecord {
        val expires = SystemClock.elapsedRealtime() + InstallPermission.SETTINGS_BUDGET_MS
        val application = owner(context)
        val current = selected(application, expectedRevision, operationId, generation)
        val phase = current.operation?.phase
        if (phase != JournalRecord.Phase.PERMISSION && phase != JournalRecord.Phase.READY
            && phase != JournalRecord.Phase.CHECKPOINTING) throw JournalFailure("invalid_state")
        InstallPermission.open(application, expires)
        return current
    }

    /** Observe or advance an already accepted download on the bounded foreground worker. */
    @Synchronized
    fun observeDownload(context: Context, revision: Long): DownloadReport {
        val application = owner(context)
        val before = load(application)
        val operation = before.operation ?: return DownloadReport(before)
        if (before.revision != revision) return DownloadReport(before)
        return when (operation.phase) {
            JournalRecord.Phase.ACCEPTED, JournalRecord.Phase.PERMISSION ->
                DownloadReport(beginDownload(application, before, operation))
            JournalRecord.Phase.ENQUEUEING -> recoverDownload(application, before, operation, false)
            JournalRecord.Phase.DOWNLOADING -> {
                val id = operation.downloadId ?: throw JournalFailure("invalid_state")
                val download = UpdateDownload(application, operation)
                settleDownload(application, before, operation, download, download.query(id))
            }
            JournalRecord.Phase.CANCELLING_DOWNLOAD -> DownloadReport(finishCancellation(application, before))
            else -> DownloadReport(before)
        }
    }

    /** Advance private APK preparation only on the foreground owner, never on a broadcast. */
    @Synchronized
    fun verifyDownload(context: Context, revision: Long): JournalRecord {
        val application = owner(context)
        val before = load(application)
        val operation = before.operation ?: return before
        if (before.revision != revision) return before
        return when (operation.phase) {
            JournalRecord.Phase.DOWNLOADED -> replace(application, before, operation.copy(phase = JournalRecord.Phase.VERIFYING))
            JournalRecord.Phase.VERIFYING -> finishVerification(application, before, operation)
            else -> before
        }
    }

    private fun finishVerification(context: Context, before: JournalRecord, operation: JournalRecord.Operation): JournalRecord {
        try {
            ApkVerification.stage(context, operation)
        } catch (rejection: RejectedApk) {
            return failed(context, before, operation, rejection.outcome)
        } catch (_: Exception) {
            return failed(context, before, operation, "verification_storage")
        }
        return replace(context, before, operation.copy(phase = JournalRecord.Phase.READY))
    }

    /** Bind and stream only this exact ready operation, before taking a reading checkpoint. */
    @Synchronized
    fun stageInstall(context: Context, revision: Long, id: String, generation: Long): JournalRecord {
        val application = owner(context)
        val before = selected(application, revision, id, generation)
        val operation = before.operation ?: throw JournalFailure("conflict")
        if (operation.phase != JournalRecord.Phase.READY) throw JournalFailure("invalid_state")
        val installer = UpdateInstaller(application)
        val preparation = try {
            installer.prepare(operation)
        } catch (rejection: RejectedApk) {
            return failed(application, before, operation, rejection.outcome)
        }
        val boot = bootCount(application) ?: throw JournalFailure("install_session_unavailable")
        val creating = replace(application, before, operation.copy(phase = JournalRecord.Phase.CREATING_SESSION,
            sessionBootCount = boot))
        val sessionId = try {
            installer.create(preparation)
        } catch (_: Exception) {
            // Binder could have created it even if no ID reached this process.
            return creating
        }
        val staged = operation.copy(phase = JournalRecord.Phase.STAGING, sessionId = sessionId)
        val current = replace(application, creating, staged)
        val outcome = try {
            installer.stream(staged, preparation)
            null
        } catch (rejection: RejectedApk) {
            rejection.outcome
        } catch (_: Exception) {
            "install_failed"
        }
        if (outcome != null) {
            installer.abandonUncommitted(sessionId)
            return failed(application, current, staged, outcome)
        }
        return replace(application, current, staged.copy(phase = JournalRecord.Phase.CHECKPOINTING))
    }

    /** The root's live proof is required by the typed JNI command; never repeat a submitted call. */
    @Synchronized
    fun commitInstall(context: Context, revision: Long, id: String, generation: Long, expires: Long, focus: Any): JournalRecord {
        val application = owner(context)
        val before = selected(application, revision, id, generation)
        val operation = before.operation ?: throw JournalFailure("conflict")
        if (operation.phase != JournalRecord.Phase.CHECKPOINTING) throw JournalFailure("invalid_state")
        val boot = bootCount(application) ?: throw JournalFailure("install_session_unavailable")
        val committing = operation.copy(phase = JournalRecord.Phase.COMMITTING, sessionBootCount = boot)
        var current = before
        val submitted = try {
            UpdateInstaller(application).commit(operation, expires, focus,
                admit = { current = replace(application, before, committing) },
                restore = { replace(application, current, operation) })
        } catch (_: RejectedApk) {
            throw JournalFailure("install_artifact_changed")
        }
        return if (submitted) current else unknownInstall(application, current, committing)
    }

    /** An explicit request may open only the original OS continuation for the current session. */
    @Synchronized
    fun openInstallConfirmation(context: Context, revision: Long, id: String, generation: Long): JournalRecord {
        val application = owner(context)
        val current = selected(application, revision, id, generation)
        val operation = current.operation ?: throw JournalFailure("conflict")
        if (operation.phase != JournalRecord.Phase.CONFIRMATION) throw JournalFailure("invalid_state")
        val sessionId = operation.sessionId ?: throw JournalFailure("invalid_state")
        if (UpdateInstaller(application).owned(sessionId) == null) throw JournalFailure("install_confirmation_unavailable")
        InstallConfirmation.open(application, operation)
        return current
    }

    /** Reconcile local facts without starting a download, creating a session or submitting one. */
    @Synchronized
    fun reconcileInstall(context: Context): JournalRecord {
        val application = owner(context)
        val before = load(application)
        val operation = before.operation ?: return before
        if (operation.phase.terminal) return before
        val installed = UpdateRecovery.installed(application)
        val covered = UpdateRecovery.covers(installed, operation)
        val observed = when (operation.phase) {
            JournalRecord.Phase.ENQUEUEING -> recoverDownload(application, before, operation, false).journal
            JournalRecord.Phase.DOWNLOADING, JournalRecord.Phase.DOWNLOADED,
            JournalRecord.Phase.VERIFYING, JournalRecord.Phase.READY -> {
                val id = operation.downloadId ?: throw JournalFailure("invalid_state")
                val download = UpdateDownload(application, operation)
                val row = download.query(id)
                if (!covered && operation.phase == JournalRecord.Phase.DOWNLOADING) {
                    settleDownload(application, before, operation, download, row).journal
                } else before
            }
            JournalRecord.Phase.CANCELLING_DOWNLOAD -> finishCancellation(application, before)
            JournalRecord.Phase.CREATING_SESSION -> recoverCreation(application, before, operation, covered)
            JournalRecord.Phase.STAGING, JournalRecord.Phase.CHECKPOINTING ->
                recoverStaging(application, before, operation, covered)
            JournalRecord.Phase.COMMITTING, JournalRecord.Phase.CONFIRMATION, JournalRecord.Phase.UNKNOWN ->
                recoverCommit(application, before, operation, installed)
            else -> before
        }
        // If enqueue was interrupted, first let the exact row/absence fence resolve.
        val active = observed.operation ?: return observed
        return if (covered && active.phase in setOf(JournalRecord.Phase.ACCEPTED, JournalRecord.Phase.PERMISSION,
                JournalRecord.Phase.DOWNLOADING, JournalRecord.Phase.DOWNLOADED, JournalRecord.Phase.VERIFYING,
                JournalRecord.Phase.READY)) {
            installationReceipt(application, observed, active, "already_installed")
        } else observed
    }

    private fun recoverStaging(context: Context, before: JournalRecord, operation: JournalRecord.Operation,
                               covered: Boolean): JournalRecord {
        val installer = UpdateInstaller(context)
        val id = operation.sessionId ?: throw JournalFailure("invalid_state")
        if (!covered && operation.phase == JournalRecord.Phase.CHECKPOINTING && installer.prepared(operation)
            && installer.owned(id) != null) return before
        installer.abandonUncommitted(id)
        return if (covered) installationReceipt(context, before, operation, "already_installed")
            else failed(context, before, operation, "install_interrupted")
    }

    private fun recoverCommit(context: Context, before: JournalRecord, operation: JournalRecord.Operation,
                              installed: InstalledApp?): JournalRecord {
        if (operation.installSuccessReported && UpdateRecovery.exact(installed, operation)) {
            return installationReceipt(context, before, operation, "installed")
        }
        val installer = UpdateInstaller(context)
        val id = operation.sessionId ?: throw JournalFailure("invalid_state")
        val info = installer.owned(id)
        val covered = UpdateRecovery.covers(installed, operation)
        if (info == null) {
            return if (covered) installationReceipt(context, before, operation, "already_installed")
                else unknownInstall(context, before, operation)
        }
        if (!installer.unsealed(info)) return before
        val admittedBoot = operation.sessionBootCount
        if (admittedBoot != null && (bootCount(context) ?: admittedBoot) > admittedBoot) {
            // No earlier-boot Binder call can still seal this exact uncommitted row.
            installer.abandonUncommitted(id)
            return if (covered) installationReceipt(context, before, operation, "already_installed")
                else failed(context, before, operation, "install_interrupted")
        }
        return unknownInstall(context, before, operation)
    }

    private fun recoverCreation(context: Context, before: JournalRecord, operation: JournalRecord.Operation,
                                covered: Boolean): JournalRecord {
        val installer = UpdateInstaller(context)
        val session = installer.interruptedCreation()
        val current = if (session != null) {
            // Persist the discovered ID before asking Android to remove it.
            val bound = operation.copy(phase = JournalRecord.Phase.STAGING, sessionId = session.sessionId, sessionBootCount = null)
            val staged = replace(context, before, bound)
            installer.abandonUncommitted(session.sessionId)
            staged
        } else {
            val admittedBoot = operation.sessionBootCount ?: return before
            if ((bootCount(context) ?: admittedBoot) <= admittedBoot) return before
            before
        }
        val resolved = current.operation ?: throw JournalFailure("invalid_state")
        return if (covered) installationReceipt(context, current, resolved, "already_installed")
            else failed(context, current, resolved, "install_interrupted")
    }

    /** Persist only authentic exact-session results, independently of any running reader UI. */
    @Synchronized
    fun installResult(context: Context, key: InstallResultReceiver.Key, status: Int, confirmation: Intent?) {
        val application = owner(context)
        val before = load(application)
        val operation = before.operation ?: return
        if (!key.matches(operation) || operation.installSuccessReported || operation.phase !in setOf(
                JournalRecord.Phase.COMMITTING, JournalRecord.Phase.CONFIRMATION, JournalRecord.Phase.UNKNOWN)) return
        when (status) {
            PackageInstaller.STATUS_PENDING_USER_ACTION -> {
                if (operation.phase != JournalRecord.Phase.CONFIRMATION) {
                    replace(application, before, operation.copy(phase = JournalRecord.Phase.CONFIRMATION))
                }
                InstallConfirmation.remember(key, confirmation)
                return
            }
            PackageInstaller.STATUS_SUCCESS -> {
                val observed = operation.copy(phase = JournalRecord.Phase.UNKNOWN, installSuccessReported = true)
                val reported = replace(application, before, observed)
                InstallConfirmation.clear(operation)
                confirmInstalled(application, reported, observed)
                return
            }
            PackageInstaller.STATUS_FAILURE_ABORTED -> cancelled(application, before, operation)
            PackageInstaller.STATUS_FAILURE_BLOCKED -> failed(application, before, operation, "install_blocked")
            PackageInstaller.STATUS_FAILURE_STORAGE -> failed(application, before, operation, "install_space")
            PackageInstaller.STATUS_FAILURE_INCOMPATIBLE -> failed(application, before, operation, "install_incompatible")
            PackageInstaller.STATUS_FAILURE_CONFLICT -> failed(application, before, operation, "install_conflict")
            PackageInstaller.STATUS_FAILURE, PackageInstaller.STATUS_FAILURE_INVALID, PackageInstaller.STATUS_FAILURE_TIMEOUT ->
                failed(application, before, operation, "install_failed")
            else -> {
                unknownInstall(application, before, operation)
                return
            }
        }
        InstallConfirmation.clear(operation)
    }

    private fun confirmInstalled(context: Context, before: JournalRecord, operation: JournalRecord.Operation): JournalRecord =
        if (UpdateRecovery.exact(UpdateRecovery.installed(context), operation)) {
            installationReceipt(context, before, operation, "installed")
        } else before

    private fun installationReceipt(context: Context, before: JournalRecord, operation: JournalRecord.Operation,
                                    outcome: String): JournalRecord {
        val installed = replace(context, before, operation.copy(phase = JournalRecord.Phase.INSTALLED,
            receipt = JournalRecord.Receipt(outcome, now()), enqueueBootCount = null, sessionBootCount = null,
            installSuccessReported = operation.installSuccessReported && outcome == "already_installed"))
        InstallConfirmation.clear(operation)
        return installed
    }

    private fun unknownInstall(context: Context, before: JournalRecord, operation: JournalRecord.Operation): JournalRecord {
        val current = if (operation.phase == JournalRecord.Phase.UNKNOWN) before else {
            replace(context, before, operation.copy(phase = JournalRecord.Phase.UNKNOWN))
        }
        InstallConfirmation.clear(operation)
        return current
    }

    /** Coalesced wakes inspect only the currently owned row, never the broadcast's ID. */
    @Synchronized
    fun downloadWakeup(context: Context) {
        val application = owner(context)
        val before = load(application)
        val operation = before.operation ?: return
        when (operation.phase) {
            JournalRecord.Phase.ENQUEUEING -> recoverDownload(application, before, operation, true)
            JournalRecord.Phase.DOWNLOADING -> {
                val id = operation.downloadId ?: throw JournalFailure("invalid_state")
                val download = UpdateDownload(application, operation)
                settleDownload(application, before, operation, download, download.query(id))
            }
            JournalRecord.Phase.CANCELLING_DOWNLOAD -> finishCancellation(application, before)
            else -> Unit
        }
    }

    private fun beginDownload(context: Context, before: JournalRecord, operation: JournalRecord.Operation): JournalRecord {
        if (!UiRotation.hasFocusedReader()) return before
        if (operation.candidate.versionCode <= InstalledApp.read(context).versionCode) {
            return failed(context, before, operation, "download_obsolete")
        }
        val waiting = operation.copy(phase = JournalRecord.Phase.PERMISSION)
        if (InstallPermission.access(context) == InstallPermission.Access.SOURCE_BLOCKED) {
            return if (operation.phase == JournalRecord.Phase.PERMISSION) before else replace(context, before, waiting)
        }
        val (download, request) = try {
            val download = UpdateDownload(context, operation)
            download to download.prepare()
        } catch (failure: JournalFailure) {
            return failed(context, before, operation, if (failure.code == "download_space") "download_space" else "storage_failed")
        }
        // An interrupted or ambiguous enqueue can only be reconciled, not replayed.
        val admitted = replace(context, before, operation.copy(phase = JournalRecord.Phase.ENQUEUEING,
            enqueueBootCount = bootCount(context)))
        val finalAccess = try {
            InstallPermission.access(context)
        } catch (failure: JournalFailure) {
            // This read is before the only call that can insert a row.
            replace(context, admitted, waiting)
            throw failure
        }
        if (finalAccess == InstallPermission.Access.SOURCE_BLOCKED) {
            // No system insertion has been called yet, so it is safe to wait again.
            return replace(context, admitted, waiting)
        }
        if (!UiRotation.hasFocusedReader()) {
            // Focus was lost while preparing the request. The system was not called.
            return replace(context, admitted, operation)
        }
        val id = download.enqueue(request) ?: return admitted
        return replace(context, admitted, operation.copy(phase = JournalRecord.Phase.DOWNLOADING, downloadId = id))
    }

    private fun recoverDownload(context: Context, before: JournalRecord, operation: JournalRecord.Operation,
                                fromBroadcast: Boolean): DownloadReport {
        val download = UpdateDownload(context, operation)
        val row = download.recover()
        if (row == null) {
            val admittedBoot = operation.enqueueBootCount
            if (!fromBroadcast && admittedBoot != null && (bootCount(context) ?: admittedBoot) > admittedBoot
                && download.fileAbsent()) {
                // No earlier-boot Binder insert can still be in flight, and neither
                // the app's complete row lookup nor the destination found this operation.
                return DownloadReport(failed(context, before, operation, "download_missing"))
            }
            return DownloadReport(before)
        }
        val bound = operation.copy(phase = JournalRecord.Phase.DOWNLOADING, downloadId = row.id, enqueueBootCount = null)
        val after = replace(context, before, bound)
        return settleDownload(context, after, bound, download, row)
    }

    private fun settleDownload(context: Context, before: JournalRecord, operation: JournalRecord.Operation,
                               download: UpdateDownload, row: UpdateDownload.Row?): DownloadReport {
        val after = when {
            row == null -> failed(context, before, operation, "download_missing")
            row.status == DownloadManager.STATUS_SUCCESSFUL -> {
                val failure = download.completionFailure(row)
                if (failure == null) {
                    replace(context, before, operation.copy(phase = JournalRecord.Phase.DOWNLOADED))
                } else failed(context, before, operation, failure)
            }
            row.status == DownloadManager.STATUS_FAILED -> {
                val outcome = if (row.reason == DownloadManager.ERROR_INSUFFICIENT_SPACE) "download_space" else "download_failed"
                failed(context, before, operation, outcome)
            }
            else -> return DownloadReport(before, download.progress(row), checkedRow = true)
        }
        return DownloadReport(after, checkedRow = true)
    }

    private fun finishCancellation(context: Context, pending: JournalRecord): JournalRecord {
        val operation = pending.operation ?: throw JournalFailure("conflict")
        val id = operation.downloadId ?: throw JournalFailure("invalid_state")
        UpdateDownload(context, operation).remove(id)
        VerifiedArtifact(context, operation).clear()
        return cancelled(context, pending, operation)
    }

    private fun cancelled(context: Context, before: JournalRecord, operation: JournalRecord.Operation): JournalRecord =
        replace(context, before, operation.copy(phase = JournalRecord.Phase.CANCELLED,
            receipt = JournalRecord.Receipt("cancelled", now()), sessionBootCount = null))

    private fun failed(context: Context, before: JournalRecord, operation: JournalRecord.Operation, outcome: String): JournalRecord =
        replace(context, before, operation.copy(phase = JournalRecord.Phase.FAILED,
            receipt = JournalRecord.Receipt(outcome, now()), enqueueBootCount = null, sessionBootCount = null))

    private fun replace(context: Context, before: JournalRecord, operation: JournalRecord.Operation?): JournalRecord {
        val after = before.copy(revision = increment(before.revision), operation = operation)
        JournalPersistence.persist(context, before, after)
        // Notification availability is independent of the acknowledged transaction.
        runCatching { UpdateNotifications.afterCommit(context, before.operation, after.operation) }
        return after
    }

    private fun selected(context: Context, revision: Long, id: String, generation: Long): JournalRecord {
        require(revision >= 0 && generation > 0 && id.length == 32 && id.all { it in '0'..'9' || it in 'a'..'f' })
        val current = load(context)
        val operation = current.operation ?: throw JournalFailure("conflict")
        if (current.revision != revision || current.generation != generation
            || operation.id != id || operation.generation != generation) {
            throw JournalFailure("conflict")
        }
        return current
    }

    private fun owner(context: Context): Context {
        if (Looper.myLooper() == Looper.getMainLooper()) throw JournalFailure("wrong_thread")
        JournalPersistence.requireAvailable()
        val application = context.applicationContext
        require(application.packageName == "app.kavi.reader")
        return application
    }

    private fun increment(value: Long): Long {
        if (value == Long.MAX_VALUE) throw JournalFailure("invalid_state")
        return value + 1
    }

    private fun bootCount(context: Context): Int? =
        Settings.Global.getInt(context.contentResolver, Settings.Global.BOOT_COUNT, -1).takeIf { it >= 0 }

    private fun now(): Long = System.currentTimeMillis().also { require(it >= 0) }
}
