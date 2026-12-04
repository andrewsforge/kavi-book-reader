package app.kavi.reader.update

import android.content.BroadcastReceiver
import java.util.concurrent.ArrayBlockingQueue
import java.util.concurrent.RejectedExecutionException
import java.util.concurrent.ScheduledThreadPoolExecutor
import java.util.concurrent.ThreadPoolExecutor
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean

/** Bounded wakeups only; foreground reconciliation is the fallback for a missed wake. */
internal object UpdateWakeups {
    private const val RECEIVER_BUDGET_SECONDS = 7L
    private val worker = ThreadPoolExecutor(1, 1, 10, TimeUnit.SECONDS, ArrayBlockingQueue(1))
        .apply { allowCoreThreadTimeOut(true) }
    private val deadline = ScheduledThreadPoolExecutor(1).apply {
        removeOnCancelPolicy = true
        setKeepAliveTime(10, TimeUnit.SECONDS)
        allowCoreThreadTimeOut(true)
    }

    /** Finish the Android acknowledgement independently of the already admitted work. */
    fun submit(pending: BroadcastReceiver.PendingResult, wake: () -> Unit) {
        val finished = AtomicBoolean(false)
        val finish = Runnable { if (finished.compareAndSet(false, true)) pending.finish() }
        val expiry = try {
            deadline.schedule(finish, RECEIVER_BUDGET_SECONDS, TimeUnit.SECONDS)
        } catch (_: RejectedExecutionException) {
            finish.run()
            return
        }
        try {
            worker.execute {
                try {
                    wake()
                } catch (_: Exception) {
                    // A failed wakeup leaves the durable intent for foreground reconciliation.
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
}
