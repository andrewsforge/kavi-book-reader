package app.kavi.reader.update

import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageInstaller
import android.net.Uri
import android.os.Build
import java.util.concurrent.ArrayBlockingQueue
import java.util.concurrent.RejectedExecutionException
import java.util.concurrent.ScheduledThreadPoolExecutor
import java.util.concurrent.ThreadPoolExecutor
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean

/** Receive only a status for the explicit system capability created for one owned commit. */
class InstallResultReceiver : BroadcastReceiver() {
    internal data class Key(val id: String, val generation: Long, val sessionId: Int) {
        fun uri(): Uri = Uri.Builder().scheme("kavi-update").authority("install-result")
            .appendPath(id).appendPath(generation.toString()).appendPath(sessionId.toString()).build()

        fun matches(operation: JournalRecord.Operation): Boolean =
            id == operation.id && generation == operation.generation && sessionId == operation.sessionId
    }

    override fun onReceive(context: Context, intent: Intent) {
        val key = try {
            key(intent, context.packageName)
        } catch (_: Exception) {
            null
        } ?: return
        val application = context.applicationContext
        val pending = goAsync()
        val finished = AtomicBoolean(false)
        val finish = Runnable { if (finished.compareAndSet(false, true)) pending.finish() }
        val expiry = try {
            deadline.schedule(finish, 7, TimeUnit.SECONDS)
        } catch (_: RejectedExecutionException) {
            finish.run()
            return
        }
        try {
            worker.execute {
                try {
                    val status = intent.getIntExtra(PackageInstaller.EXTRA_STATUS, Int.MIN_VALUE)
                    val confirmation = if (status == PackageInstaller.STATUS_PENDING_USER_ACTION) systemIntent(intent) else null
                    UpdateJournal.installResult(application, key, status, confirmation)
                } catch (_: Exception) {
                    // A missing acknowledgement cannot become a successful or retryable commit.
                } finally {
                    expiry.cancel(false)
                    finish.run()
                }
            }
        } catch (_: RejectedExecutionException) {
            expiry.cancel(false)
            finish.run()
        }
    }

    companion object {
        private const val ACTION = "app.kavi.reader.action.INSTALL_RESULT"
        private val worker = ThreadPoolExecutor(1, 1, 10, TimeUnit.SECONDS, ArrayBlockingQueue(4))
            .apply { allowCoreThreadTimeOut(true) }
        private val deadline = ScheduledThreadPoolExecutor(1).apply {
            removeOnCancelPolicy = true
            setKeepAliveTime(10, TimeUnit.SECONDS)
            allowCoreThreadTimeOut(true)
        }

        /** Mutable only for platform status fill-in; component and per-attempt data are fixed. */
        internal fun sender(context: Context, operation: JournalRecord.Operation): PendingIntent {
            val sessionId = operation.sessionId ?: throw JournalFailure("invalid_state")
            val key = Key(operation.id, operation.generation, sessionId)
            val result = Intent(context, InstallResultReceiver::class.java).setPackage(context.packageName)
                .setAction(ACTION).setData(key.uri())
            val flags = if (Build.VERSION.SDK_INT >= 31) PendingIntent.FLAG_MUTABLE else 0
            return PendingIntent.getBroadcast(context, sessionId, result, flags)
        }

        private fun key(intent: Intent, packageName: String): Key? {
            if (intent.action != ACTION) return null
            val data = intent.data ?: return null
            val parts = data.pathSegments
            if (parts.size != 3 || parts[0].length != 32 || !parts[0].all { it in '0'..'9' || it in 'a'..'f' }) return null
            val generation = parts[1].toLongOrNull()?.takeIf { it > 0 } ?: return null
            val session = parts[2].toIntOrNull()?.takeIf { it > 0 } ?: return null
            val result = Key(parts[0], generation, session)
            if (result.uri() != data || intent.getIntExtra(PackageInstaller.EXTRA_SESSION_ID, -1) != session) return null
            val reportedPackage = intent.getStringExtra(PackageInstaller.EXTRA_PACKAGE_NAME)
            return if (reportedPackage == null || reportedPackage == packageName) result else null
        }

        @Suppress("DEPRECATION") // Parcelable compatibility for API 24-32.
        private fun systemIntent(result: Intent): Intent? = try {
            if (Build.VERSION.SDK_INT >= 33) result.getParcelableExtra(Intent.EXTRA_INTENT, Intent::class.java)
            else result.getParcelableExtra(Intent.EXTRA_INTENT)
        } catch (_: Exception) {
            null
        }
    }
}
