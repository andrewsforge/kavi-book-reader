package app.kavi.reader.update

import android.Manifest
import android.app.Activity
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.SystemClock
import app.kavi.reader.UiRotation
import org.json.JSONObject
import java.lang.ref.WeakReference

/** Optional system notices are projections of acknowledged state, not an update owner. */
internal object UpdateNotifications {
    private const val CHANNEL = "kavi_reader_updates"
    private const val NOTICE_ID = 0x4b555044
    private const val PERMISSION_REQUEST = 0x4b55
    private const val OPEN_ACTION = "app.kavi.reader.action.SHOW_UPDATE"
    private const val READER_ACTIVITY = "dev.dioxus.main.MainActivity"
    private var promptedFrom: Any? = null // Android main thread only.
    private var observedIntent: WeakReference<Intent>? = null

    private data class Entry(val id: String, val generation: Long, val phase: String) {
        fun uri(): Uri = Uri.Builder().scheme("kavi-update").authority("continuation")
            .appendPath(id).appendPath(generation.toString()).appendPath(phase).build()

        fun toJson(): JSONObject = JSONObject().put("id", id).put("generation", generation).put("phase", phase)
    }

    /** Notify once on a durable transition while the reader is not focused. */
    @Suppress("DEPRECATION") // API 24-25 use the builder without a channel.
    fun afterCommit(context: Context, before: JournalRecord.Operation?, after: JournalRecord.Operation?) {
        if (before?.id == after?.id && before?.phase == after?.phase) return
        val manager = context.getSystemService(NotificationManager::class.java) ?: return
        val phase = after?.phase
        val notice = after?.notice
        val body = if (notice == null) null else when (phase) {
            JournalRecord.Phase.DOWNLOADED -> notice.downloaded
            JournalRecord.Phase.READY -> notice.ready
            JournalRecord.Phase.CONFIRMATION -> notice.confirmation
            JournalRecord.Phase.INSTALLED -> if (after?.receipt?.outcome == "already_installed") notice.alreadyInstalled else notice.installed
            JournalRecord.Phase.CANCELLED -> notice.cancelled
            JournalRecord.Phase.FAILED -> notice.failed
            else -> null
        }
        if (after == null || phase == null || notice == null || body == null || UiRotation.hasFocusedReader()
            || !manager.areNotificationsEnabled() || (Build.VERSION.SDK_INT >= 33 &&
                context.checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED)) {
            manager.cancel(NOTICE_ID)
            return
        }
        val builder = if (Build.VERSION.SDK_INT >= 26) {
            manager.createNotificationChannel(NotificationChannel(CHANNEL, notice.channel, NotificationManager.IMPORTANCE_LOW))
            val channel = manager.getNotificationChannel(CHANNEL) ?: return
            if (channel.importance == NotificationManager.IMPORTANCE_NONE) return
            Notification.Builder(context, CHANNEL)
        } else Notification.Builder(context)
        val entry = Entry(after.id, after.generation, phase.wire)
        val intent = Intent(OPEN_ACTION).setComponent(ComponentName(context.packageName, READER_ACTIVITY))
            .setPackage(context.packageName).setData(entry.uri()).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        val open = PendingIntent.getActivity(context, NOTICE_ID, intent, PendingIntent.FLAG_IMMUTABLE)
        if (UiRotation.hasFocusedReader()) return
        manager.notify(NOTICE_ID, builder.setSmallIcon(android.R.drawable.stat_sys_download_done)
            .setContentTitle(notice.title).setContentText(body).setStyle(Notification.BigTextStyle().bigText(body))
            .setContentIntent(open).setAutoCancel(true).setOnlyAlertOnce(true).setVisibility(Notification.VISIBILITY_PRIVATE)
            .setCategory(Notification.CATEGORY_STATUS).build())
    }

    /** Query current Android permission and consume one foreground read-only Activity hint. */
    fun sample(activity: Activity, request: Boolean): JSONObject {
        if (activity.packageName != "app.kavi.reader" || activity.javaClass.name != READER_ACTIVITY
            || activity.isFinishing || activity.isDestroyed || !activity.hasWindowFocus() || !UiRotation.hasFocusedReader()) {
            throw JournalFailure("notification_unavailable")
        }
        val manager = activity.getSystemService(NotificationManager::class.java)
            ?: throw JournalFailure("notification_unavailable")
        val requestable = Build.VERSION.SDK_INT >= 33 && activity.checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) !=
            PackageManager.PERMISSION_GRANTED
        val enabled = manager.areNotificationsEnabled() && !requestable && (Build.VERSION.SDK_INT < 26 ||
            manager.getNotificationChannel(CHANNEL)?.importance != NotificationManager.IMPORTANCE_NONE)
        if (request && requestable) requestPermission(activity)
        val permission = if (enabled) "enabled" else if (requestable) "requestable" else "disabled"
        return JSONObject().put("status", "ok").put("permission", permission)
            .put("entry", takeEntry(activity) ?: JSONObject.NULL)
    }

    /** An incoming Activity intent is only a bounded, read-only continuation hint. */
    private fun takeEntry(activity: Activity): JSONObject? {
        val intent = activity.intent ?: return null
        if (observedIntent?.get() === intent) return null
        observedIntent = WeakReference(intent)
        if (intent.action != OPEN_ACTION || (intent.dataString?.length ?: 0) !in 1..128) return null
        val uri = intent.data ?: return null
        val parts = uri.pathSegments
        if (parts.size != 3 || parts[0].length != 32 || !parts[0].all { it in '0'..'9' || it in 'a'..'f' }) return null
        val generation = parts[1].toLongOrNull()?.takeIf { it > 0 } ?: return null
        if (parts[2] !in setOf("downloaded", "ready", "confirmation", "installed", "cancelled", "failed")) return null
        val entry = Entry(parts[0], generation, parts[2])
        return if (entry.uri() == uri) entry.toJson() else null
    }

    /** Schedule the ordinary runtime prompt from one explicitly focused Activity action. */
    fun requestPermission(activity: Activity): Boolean {
        if (Build.VERSION.SDK_INT < 33 || activity.checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) ==
            PackageManager.PERMISSION_GRANTED) return false
        val focus = UiRotation.focusedReaderKey() ?: throw JournalFailure("notification_unavailable")
        val expires = SystemClock.elapsedRealtime() + 2000L
        val owner = WeakReference(activity)
        activity.runOnUiThread {
            val current = owner.get() ?: return@runOnUiThread
            if (SystemClock.elapsedRealtime() >= expires || UiRotation.focusedReaderKey() !== focus
                || !current.hasWindowFocus() || current.isFinishing || current.isDestroyed || promptedFrom === focus) {
                return@runOnUiThread
            }
            promptedFrom = focus
            runCatching { current.requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), PERMISSION_REQUEST) }
        }
        return true
    }
}
