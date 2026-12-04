package app.kavi.reader.update

import android.content.Context
import android.content.pm.PackageInstaller
import android.content.pm.PackageManager
import android.os.Build
import android.os.SystemClock
import android.system.StructStat
import app.kavi.reader.UiRotation

/** Own only this application's single, non-staged full-install session. */
internal class UpdateInstaller(private val context: Context) {
    data class Preparation(val installed: InstalledApp, val stamp: StructStat, val params: PackageInstaller.SessionParams)

    private data class Staged(val operation: JournalRecord.Operation, val preparation: Preparation)

    private val manager = context.packageManager.packageInstaller

    /** Check the uncommitted entry point before the journal admits any new system session. */
    fun prepare(operation: JournalRecord.Operation): Preparation {
        if (!UiRotation.hasFocusedReader()) throw JournalFailure("install_foreground")
        requireSource()
        if (manager.mySessions.isNotEmpty()) throw JournalFailure("install_session_unavailable")
        val installed = InstalledApp.read(context)
        val (stamp, targetSdk) = VerifiedArtifact(context, operation).inspectReady { file ->
            ApkVerification.inspectArchive(context, file, operation.candidate, installed)
        }
        val params = PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL)
        params.setAppPackageName(context.packageName)
        params.setSize(operation.candidate.size)
        if (Build.VERSION.SDK_INT >= 31) {
            params.setRequireUserAction(if (mayRequestUnattended(targetSdk)) {
                PackageInstaller.SessionParams.USER_ACTION_NOT_REQUIRED
            } else {
                PackageInstaller.SessionParams.USER_ACTION_REQUIRED
            })
        }
        return Preparation(installed, stamp, params)
    }

    /** The caller must persist creation intent first and bind the returned ID before writing. */
    fun create(preparation: Preparation): Int = manager.createSession(preparation.params).also { require(it > 0) }

    /** Verify the actual private input while streaming, close every writer, then retain the stamp. */
    fun stream(operation: JournalRecord.Operation, preparation: Preparation) {
        val id = operation.sessionId ?: throw JournalFailure("invalid_state")
        val info = owned(id) ?: throw JournalFailure("install_session_unavailable")
        requireUnsealed(info)
        manager.openSession(id).use { session ->
            if (session.names.isNotEmpty()) throw JournalFailure("install_session_unavailable")
            session.openWrite(BASE, 0, operation.candidate.size).use { output ->
                VerifiedArtifact(context, operation).check(output, preparation.stamp)
                session.fsync(output)
            }
            requirePayload(session)
        }
        staged = Staged(operation, preparation)
    }

    /** Process-local evidence; a restarted process cannot authorize an old staged handle. */
    fun prepared(operation: JournalRecord.Operation): Boolean = preparation(operation) != null

    /**
     * Submit once. The durable intent precedes the only call that can seal the session.
     * False means the system call may have entered, not that it is safe to retry.
     */
    fun commit(operation: JournalRecord.Operation, expires: Long, focus: Any, admit: () -> Unit, restore: () -> Unit): Boolean {
        if (UiRotation.focusedReaderKey() !== focus) throw JournalFailure("install_foreground")
        val preparation = preparation(operation) ?: throw JournalFailure("install_session_unavailable")
        val id = operation.sessionId ?: throw JournalFailure("invalid_state")
        val info = owned(id) ?: throw JournalFailure("install_session_unavailable")
        requireUnsealed(info)
        val artifact = VerifiedArtifact(context, operation)
        if (InstalledApp.read(context) != preparation.installed) throw JournalFailure("stale_release")
        artifact.requireReady(preparation.stamp)
        manager.openSession(id).use { session ->
            requirePayload(session)
            val result = InstallResultReceiver.sender(context, operation)
            var submitted = false
            try {
                checkAdmission(focus, expires)
                admit()
                try {
                    if (InstalledApp.read(context) != preparation.installed) throw JournalFailure("stale_release")
                    artifact.requireReady(preparation.stamp)
                    checkAdmission(focus, expires)
                } catch (failure: Exception) {
                    // There was no platform call. Only this known refusal can restore the old phase.
                    restore()
                    throw failure
                }
                submitted = true
                staged = null
                return try {
                    session.commit(result.intentSender)
                    true
                } catch (_: Exception) {
                    false
                }
            } finally {
                if (!submitted) result.cancel()
            }
        }
    }

    /** Look up exact ownership, never a caller-selected package or an arbitrary global session. */
    fun owned(id: Int): PackageInstaller.SessionInfo? {
        val info = manager.mySessions.firstOrNull { it.sessionId == id } ?: return null
        if (!matches(info)) throw JournalFailure("install_session_unavailable")
        return info
    }

    /** Creation began with an empty own-session inventory; adoption requires one exact own row. */
    fun interruptedCreation(): PackageInstaller.SessionInfo? {
        val sessions = manager.mySessions
        if (sessions.isEmpty()) return null
        val info = sessions.singleOrNull()?.takeIf(::matches) ?: throw JournalFailure("install_session_unavailable")
        requireUnsealed(info)
        return info
    }

    /** Only callers with a durable pre-commit phase may abandon this exact owned session. */
    fun abandonUncommitted(id: Int) {
        owned(id)?.let { info ->
            requireUnsealed(info)
            manager.abandonSession(info.sessionId)
        }
        if (owned(id) != null) throw JournalFailure("install_session_unavailable")
        if (staged?.operation?.sessionId == id) staged = null
    }

    private fun preparation(operation: JournalRecord.Operation): Preparation? = staged?.takeIf {
        it.operation.id == operation.id && it.operation.generation == operation.generation &&
            it.operation.sessionId == operation.sessionId && it.operation.candidate == operation.candidate
    }?.preparation

    private fun matches(info: PackageInstaller.SessionInfo): Boolean =
        info.installerPackageName == context.packageName && info.appPackageName == context.packageName &&
            (Build.VERSION.SDK_INT < 29 || !info.isStaged)

    /** Public proof of an unsealed session is unavailable on API 24-25. */
    fun unsealed(info: PackageInstaller.SessionInfo): Boolean = Build.VERSION.SDK_INT >= 26 && !info.isSealed &&
        (Build.VERSION.SDK_INT < 29 || !info.isCommitted)

    private fun requireUnsealed(info: PackageInstaller.SessionInfo) {
        if ((Build.VERSION.SDK_INT >= 26 && info.isSealed) || (Build.VERSION.SDK_INT >= 29 && info.isCommitted)) {
            throw JournalFailure("install_session_unavailable")
        }
    }

    private fun requirePayload(session: PackageInstaller.Session) {
        if (!session.names.contentEquals(arrayOf(BASE))) throw JournalFailure("install_session_unavailable")
    }

    private fun requireSource() {
        if (InstallPermission.access(context) == InstallPermission.Access.SOURCE_BLOCKED) {
            throw JournalFailure("install_source_blocked")
        }
    }

    private fun checkAdmission(focus: Any, expires: Long) {
        requireSource()
        if (SystemClock.elapsedRealtime() >= expires || UiRotation.focusedReaderKey() !== focus) {
            throw JournalFailure("install_foreground")
        }
    }

    private fun mayRequestUnattended(targetSdk: Int): Boolean {
        // Request only the known platform policy for this self-update. Android can still require UI.
        val minimumTarget = when (Build.VERSION.SDK_INT) {
            31, 32 -> 29
            33 -> 30
            34 -> 31
            35 -> 33
            36 -> 34
            else -> return false
        }
        if (targetSdk < minimumTarget || context.checkSelfPermission(UPDATE_WITHOUT_ACTION) != PackageManager.PERMISSION_GRANTED) {
            return false
        }
        if (Build.VERSION.SDK_INT >= 34) {
            val owner = try {
                context.packageManager.getInstallSourceInfo(context.packageName).updateOwnerPackageName
            } catch (_: Exception) {
                return false
            }
            if (owner != null && owner != context.packageName) return false
        }
        return true
    }

    private companion object {
        const val BASE = "base.apk"
        const val UPDATE_WITHOUT_ACTION = "android.permission.UPDATE_PACKAGES_WITHOUT_USER_ACTION"
        // Accessed only by the serialized native journal owner.
        var staged: Staged? = null
    }
}
