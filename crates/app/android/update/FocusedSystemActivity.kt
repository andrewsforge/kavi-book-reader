package app.kavi.reader.update

import android.content.Context
import android.content.Intent
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import app.kavi.reader.UiRotation
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicReference

/** Launch an already validated system activity only from the same focused reader interval. */
internal object FocusedSystemActivity {
    private enum class Launch { QUEUED, STARTED, CANCELLED }

    fun open(context: Context, intent: Intent, focus: Any, expires: Long, unavailable: String, unconfirmed: String) {
        if (SystemClock.elapsedRealtime() >= expires || UiRotation.focusedReaderKey() !== focus) {
            throw JournalFailure(unavailable)
        }
        val completed = CountDownLatch(1)
        val dispatch = AtomicReference(Launch.QUEUED)
        val failure = AtomicReference<String?>(unavailable)
        val handler = Handler(Looper.getMainLooper())
        val launch = Runnable {
            try {
                if (SystemClock.elapsedRealtime() < expires && UiRotation.focusedReaderKey() === focus
                    && dispatch.compareAndSet(Launch.QUEUED, Launch.STARTED)) {
                    context.startActivity(intent)
                    failure.set(null)
                }
            } catch (_: Exception) {
                failure.set(unavailable)
            } finally {
                completed.countDown()
            }
        }
        if (!handler.post(launch)) throw JournalFailure(unavailable)
        try {
            val acknowledged = try {
                completed.await(maxOf(0L, expires - SystemClock.elapsedRealtime()), TimeUnit.MILLISECONDS)
            } catch (_: InterruptedException) {
                Thread.currentThread().interrupt()
                false
            }
            if (!acknowledged) {
                val removed = dispatch.compareAndSet(Launch.QUEUED, Launch.CANCELLED)
                throw JournalFailure(if (removed) unavailable else unconfirmed)
            }
        } finally {
            dispatch.compareAndSet(Launch.QUEUED, Launch.CANCELLED)
            handler.removeCallbacks(launch)
        }
        failure.get()?.let { throw JournalFailure(it) }
    }
}
