package app.kavi.reader.update

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent

/** The system replacement is a wakeup, never authority to show UI or commit again. */
class PackageReplacedReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action != Intent.ACTION_MY_PACKAGE_REPLACED) return
        val application = context.applicationContext
        UpdateWakeups.submit(goAsync()) { UpdateJournal.reconcileInstall(application) }
    }
}
