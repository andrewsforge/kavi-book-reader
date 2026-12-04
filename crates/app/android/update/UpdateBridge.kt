package app.kavi.reader.update

import android.content.Context
import android.content.pm.PackageManager
import android.os.Looper
import android.os.SystemClock
import app.kavi.reader.UiRotation
import org.json.JSONObject
import java.security.GeneralSecurityException

/** JNI-only package inspection and journal access; never registered as a JavascriptInterface. */
object UpdateBridge {
    private const val MAX_RESPONSE_BYTES = 8192

    /** Read this installed package on Rust's bounded worker and return a typed envelope. */
    @JvmStatic
    fun installedIdentity(context: Context): String {
        if (Looper.myLooper() == Looper.getMainLooper()) {
            return failure("wrong_thread")
        }
        return try {
            val result = JSONObject()
                .put("status", "ok")
                .put("identity", InstalledApp.read(context).toJson())
            val payload = result.toString()
            if (payload.toByteArray(Charsets.UTF_8).size <= MAX_RESPONSE_BYTES) payload else failure("invalid_response")
        } catch (_: PackageManager.NameNotFoundException) {
            failure("package_unavailable")
        } catch (_: SecurityException) {
            failure("package_unavailable")
        } catch (_: GeneralSecurityException) {
            failure("signing_unavailable")
        } catch (_: IllegalStateException) {
            failure("signing_unavailable")
        } catch (_: IllegalArgumentException) {
            failure("invalid_identity")
        } catch (_: Exception) {
            failure("native_failure")
        }
    }

    /** One ordered initialization admission; neither failed component becomes a default. */
    @JvmStatic
    fun initialize(context: Context): String {
        val identity = installedIdentity(context)
        val journal = journalSnapshot(context)
        return JSONObject().put("identity", identity).put("journal", journal).toString()
    }

    /** Reconcile the current journal before retrying an ambiguous mutation. */
    @JvmStatic
    fun journalSnapshot(context: Context): String = journalReply { UpdateJournal.reconcileInstall(context) }

    /** Record explicit consent; this call has no download or installer side effect. */
    @JvmStatic
    fun accept(context: Context, revision: Long, candidate: String, notice: String): String = journalReply {
        UpdateJournal.accept(context, revision, candidate, UpdateNotice.fromInput(notice))
    }

    /** Sample the live window; a notice tap supplies a hint, never a transaction mutation. */
    @JvmStatic
    fun updateContinuation(activity: android.app.Activity, requestPermission: Boolean): String = boundedReply {
        UpdateNotifications.sample(activity, requestPermission)
    }

    /** Cancel exactly this consent or its owned system download. */
    @JvmStatic
    fun cancel(context: Context, revision: Long, id: String, generation: Long): String = journalReply {
        UpdateJournal.cancel(context, revision, id, generation)
    }

    /** Acknowledge a terminal record after any owned download cleanup. */
    @JvmStatic
    fun retire(context: Context, revision: Long, id: String, generation: Long): String = journalReply {
        UpdateJournal.retire(context, revision, id, generation)
    }

    /** Advance or observe the current accepted download; never accept arbitrary request data. */
    @JvmStatic
    fun observeDownload(context: Context, revision: Long): String = boundedReply {
        UpdateJournal.observeDownload(context, revision).toJson()
    }

    /** Open the system panel only for this exact already accepted operation. */
    @JvmStatic
    fun openSourceSettings(context: Context, revision: Long, id: String, generation: Long): String = journalReply {
        UpdateJournal.openSourceSettings(context, revision, id, generation)
    }

    /** Acknowledge one foreground step of private APK preparation, with no install action. */
    @JvmStatic
    fun verifyDownload(context: Context, revision: Long): String = journalReply {
        UpdateJournal.verifyDownload(context, revision)
    }

    /** Prepare a PackageInstaller session for exactly the selected verified artifact. */
    @JvmStatic
    fun stageInstall(context: Context, revision: Long, id: String, generation: Long): String = journalReply {
        UpdateJournal.stageInstall(context, revision, id, generation)
    }

    /** Opaque identity for the same uninterrupted focused window interval; not an Activity. */
    @JvmStatic
    fun focusedReaderKey(): Any? = UiRotation.focusedReaderKey()

    /** Attempt the sole commit only while the native side of the checkpoint deadline is live. */
    @JvmStatic
    fun commitInstall(context: Context, revision: Long, id: String, generation: Long, budgetMs: Long, focus: Any): String {
        val expires = SystemClock.elapsedRealtime() + budgetMs.coerceIn(0L, 2000L)
        return journalReply { UpdateJournal.commitInstall(context, revision, id, generation, expires, focus) }
    }

    /** Read actual session ownership; never recommit after a lost result. */
    @JvmStatic
    fun reconcileInstall(context: Context): String = journalReply { UpdateJournal.reconcileInstall(context) }

    /** Open only the actual system confirmation for the selected committed operation. */
    @JvmStatic
    fun openInstallConfirmation(context: Context, revision: Long, id: String, generation: Long): String = journalReply {
        UpdateJournal.openInstallConfirmation(context, revision, id, generation)
    }

    private inline fun journalReply(read: () -> JournalRecord): String = boundedReply {
        JSONObject().put("status", "ok").put("journal", read().toJson())
    }

    private inline fun boundedReply(read: () -> JSONObject): String = try {
        val payload = read().toString()
        if (payload.toByteArray(Charsets.UTF_8).size <= 9216) payload else failure("invalid_response")
    } catch (error: JournalFailure) {
        failure(error.code)
    } catch (_: Exception) {
        failure("native_failure")
    }

    private fun failure(code: String): String = JSONObject()
        .put("status", "error")
        .put("code", code)
        .toString()
}
