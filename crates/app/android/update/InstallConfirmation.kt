package app.kavi.reader.update

import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.pm.ApplicationInfo
import android.content.pm.PackageManager
import android.os.SystemClock
import app.kavi.reader.UiRotation

/** Retain only the system-issued confirmation, never an installer intent reconstructed from an ID. */
internal object InstallConfirmation {
    private const val LAUNCH_BUDGET_MS = 2000L

    private data class Pending(val key: InstallResultReceiver.Key, val intent: Intent, var launchedFrom: Any?)

    // Accessed only by the journal owner. The durable journal retains the pending phase if this is lost.
    private var pending: Pending? = null

    fun remember(key: InstallResultReceiver.Key, intent: Intent?) {
        if (intent == null) return
        pending = Pending(key, Intent(intent), pending?.takeIf { it.key == key }?.launchedFrom)
    }

    fun clear(operation: JournalRecord.Operation) {
        if (pending?.key?.matches(operation) == true) pending = null
    }

    /** Launch the genuine continuation only from an explicit, still-focused reader action. */
    @Suppress("DEPRECATION") // MATCH_DEFAULT_ONLY with int flags also serves API 24-32.
    fun open(context: Context, operation: JournalRecord.Operation) {
        val expires = SystemClock.elapsedRealtime() + LAUNCH_BUDGET_MS
        val value = pending?.takeIf { it.key.matches(operation) } ?: throw JournalFailure("install_confirmation_unavailable")
        val focus = UiRotation.focusedReaderKey() ?: throw JournalFailure("install_foreground")
        if (value.launchedFrom === focus) throw JournalFailure("install_confirmation_unconfirmed")
        val intent = Intent(value.intent)
        if (intent.selector != null) throw JournalFailure("install_confirmation_unavailable")
        val activity = context.packageManager.resolveActivity(intent, PackageManager.MATCH_DEFAULT_ONLY)
            ?.activityInfo ?: throw JournalFailure("install_confirmation_unavailable")
        val systemFlags = ApplicationInfo.FLAG_SYSTEM or ApplicationInfo.FLAG_UPDATED_SYSTEM_APP
        if (!activity.exported || (activity.applicationInfo.flags and systemFlags) == 0) {
            throw JournalFailure("install_confirmation_unavailable")
        }
        intent.component = ComponentName(activity.packageName, activity.name)
        intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        try {
            FocusedSystemActivity.open(context, intent, focus, expires, "install_confirmation_unavailable", "install_confirmation_unconfirmed")
            value.launchedFrom = focus
        } catch (failure: JournalFailure) {
            if (failure.code == "install_confirmation_unconfirmed") value.launchedFrom = focus
            throw failure
        }
    }
}
