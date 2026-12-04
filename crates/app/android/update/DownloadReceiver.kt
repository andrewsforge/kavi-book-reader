package app.kavi.reader.update

import android.app.DownloadManager
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent

/** A completion is only a wakeup for the native journal owner. */
class DownloadReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action != DownloadManager.ACTION_DOWNLOAD_COMPLETE) return
        if (intent.getLongExtra(DownloadManager.EXTRA_DOWNLOAD_ID, -1) <= 0) return
        val application = context.applicationContext
        UpdateWakeups.submit(goAsync()) { UpdateJournal.downloadWakeup(application) }
    }
}
