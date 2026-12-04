package app.kavi.reader.update

import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.pm.ApplicationInfo
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.SystemClock
import android.provider.Settings
import app.kavi.reader.UiRotation

/** Source-specific Android trust; the application never grants it or writes a setting. */
internal object InstallPermission {
    enum class Access { SOURCE_ALLOWED, SOURCE_BLOCKED, LEGACY_INTERACTIVE }

    const val SETTINGS_BUDGET_MS = 2000L

    /** Query again at the actual side-effect boundary, not from an Activity result. */
    fun access(context: Context): Access {
        if (Build.VERSION.SDK_INT < 26) return Access.LEGACY_INTERACTIVE
        return try {
            if (context.packageManager.canRequestPackageInstalls()) Access.SOURCE_ALLOWED else Access.SOURCE_BLOCKED
        } catch (_: Exception) {
            throw JournalFailure("source_check_unavailable")
        }
    }

    /** Open only the trusted system panel for this package, after a journal-qualified click. */
    @Suppress("DEPRECATION") // MATCH_DEFAULT_ONLY with int flags also serves API 26-32.
    fun open(context: Context, expires: Long) {
        require(context.packageName == "app.kavi.reader")
        if (SystemClock.elapsedRealtime() >= expires) throw JournalFailure("source_settings_unavailable")
        if (access(context) != Access.SOURCE_BLOCKED) return
        val focus = UiRotation.focusedReaderKey() ?: throw JournalFailure("source_settings_unavailable")
        val intent = Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES,
            Uri.fromParts("package", context.packageName, null)).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        val activity = context.packageManager.resolveActivity(intent, PackageManager.MATCH_DEFAULT_ONLY)
            ?.activityInfo ?: throw JournalFailure("source_settings_unavailable")
        val systemFlags = ApplicationInfo.FLAG_SYSTEM or ApplicationInfo.FLAG_UPDATED_SYSTEM_APP
        if (!activity.exported || (activity.applicationInfo.flags and systemFlags) == 0) {
            throw JournalFailure("source_settings_unavailable")
        }
        intent.component = ComponentName(activity.packageName, activity.name)
        FocusedSystemActivity.open(context, intent, focus, expires, "source_settings_unavailable", "source_settings_unconfirmed")
    }
}
