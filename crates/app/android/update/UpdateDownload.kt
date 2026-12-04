package app.kavi.reader.update

import android.app.DownloadManager
import android.content.Context
import android.database.Cursor
import android.net.Uri
import android.os.ParcelFileDescriptor
import org.json.JSONObject
import java.io.FileNotFoundException

/** DownloadManager access only for a journal-owned, immutable consent. */
internal class UpdateDownload(context: Context, operation: JournalRecord.Operation) {
    private val manager = context.getSystemService(DownloadManager::class.java)
        ?: throw JournalFailure("native_failure")
    private val candidate = operation.candidate
    private val name = "kavi-reader-${candidate.tag}-release.apk"
    private val source = "https://github.com/andrewsforge/kavi-book-reader/releases/download/${candidate.tag}/$name"
    private val marker = "kavi-reader-update:${operation.id}"
    private val destination = DownloadDestination(context, operation.id)

    enum class State(val wire: String) {
        QUEUED("queued"), RUNNING("running"), NETWORK("network"),
        UNMETERED("unmetered"), RETRY("retry"), PAUSED("paused")
    }

    data class Progress(val state: State, val bytes: Long?) {
        fun toJson(): JSONObject = JSONObject().put("state", state.wire)
            .put("bytes", bytes ?: JSONObject.NULL)
    }

    data class Row(val id: Long, val status: Int, val reason: Int, val bytes: Long, val total: Long)

    /** Require enough space and pin all request details before recording enqueue admission. */
    fun prepare(): DownloadManager.Request {
        destination.prepare(candidate.size)
        return DownloadManager.Request(Uri.parse(source))
            .setTitle(name)
            .setDescription(marker)
            .setDestinationUri(destination.uri)
            .setAllowedOverMetered(false)
            .setAllowedOverRoaming(false)
            .setNotificationVisibility(DownloadManager.Request.VISIBILITY_HIDDEN)
    }

    /** An absent result does not prove that the provider never inserted a row. */
    fun enqueue(request: DownloadManager.Request): Long? = try {
        manager.enqueue(request).takeIf { it > 0 }
    } catch (_: RuntimeException) {
        // The journal remains enqueueing. Only a proved existing row can advance it.
        null
    }

    /** Recover the ID only from a unique app-owned row with this operation's marker. */
    fun recover(): Row? = cursor(DownloadManager.Query()).use { rows ->
        var found: Row? = null
        var scanned = 0
        while (rows.moveToNext()) {
            if (++scanned > MAX_RECOVERY_ROWS) throw JournalFailure("download_mismatch")
            if (rows.text(DownloadManager.COLUMN_DESCRIPTION) == marker) {
                if (found != null) throw JournalFailure("download_mismatch")
                found = matching(rows)
            }
        }
        found
    }

    /** A missing row is not a successful or zero-byte transfer. */
    fun query(id: Long): Row? = cursor(DownloadManager.Query().setFilterById(id)).use { rows ->
        if (!rows.moveToFirst()) return@use null
        val row = matching(rows)
        if (row.id != id || rows.moveToNext()) throw JournalFailure("download_mismatch")
        row
    }

    /** Classify only actual pending/running/paused states and consistent byte counts. */
    fun progress(row: Row): Progress {
        val state = when (row.status) {
            DownloadManager.STATUS_PENDING -> State.QUEUED
            DownloadManager.STATUS_RUNNING -> State.RUNNING
            DownloadManager.STATUS_PAUSED -> when (row.reason) {
                DownloadManager.PAUSED_WAITING_FOR_NETWORK -> State.NETWORK
                DownloadManager.PAUSED_QUEUED_FOR_WIFI -> State.UNMETERED
                DownloadManager.PAUSED_WAITING_TO_RETRY -> State.RETRY
                else -> State.PAUSED
            }
            else -> throw JournalFailure("invalid_response")
        }
        val bytes = row.bytes.takeIf {
            state != State.QUEUED && row.total == candidate.size && it in 0..candidate.size
        }
        return Progress(state, bytes)
    }

    /** A successful row must agree with the recorded extent and the actual owned file. */
    fun completionFailure(row: Row): String? {
        val size = destination.size() ?: return "download_missing"
        return if (row.bytes == candidate.size && row.total == candidate.size
            && size == candidate.size) null else "download_size"
    }

    /** Open the verified manager-owned location read-only, not a cursor-supplied path. */
    fun openCompleted(id: Long): ParcelFileDescriptor = try {
        val row = query(id) ?: throw RejectedApk("verification_source")
        if (row.status != DownloadManager.STATUS_SUCCESSFUL) throw RejectedApk("verification_source")
        when (completionFailure(row)) {
            null -> Unit
            "download_size" -> throw RejectedApk("verification_size")
            else -> throw RejectedApk("verification_source")
        }
        manager.openDownloadedFile(id) ?: throw RejectedApk("verification_source")
    } catch (_: JournalFailure) {
        throw RejectedApk("verification_source")
    } catch (_: FileNotFoundException) {
        throw RejectedApk("verification_source")
    }

    /** Absence is useful only after a successful row lookup and a boot barrier. */
    fun fileAbsent(): Boolean = destination.size() == null

    /** Cancel the matched OS row and confirm that no owned destination remains. */
    fun remove(id: Long) {
        if (query(id) != null) {
            val removed = manager.remove(id)
            if (removed !in 0..1 || query(id) != null) throw JournalFailure("storage")
        }
        // Never unlink by a cursor path or assume ownership of an unexplained leftover.
        if (!fileAbsent()) throw JournalFailure("storage")
    }

    private fun cursor(query: DownloadManager.Query): Cursor = manager.query(query)
        ?: throw JournalFailure("native_failure")

    private fun matching(row: Cursor): Row {
        val id = row.number(DownloadManager.COLUMN_ID)
        val status = row.number(DownloadManager.COLUMN_STATUS).toInt()
        val local = row.text(DownloadManager.COLUMN_LOCAL_URI)
        if (id <= 0 || row.text(DownloadManager.COLUMN_DESCRIPTION) != marker
            || row.text(DownloadManager.COLUMN_URI) != source
            || (local != null && local != destination.uri.toString())
            || (local == null && status == DownloadManager.STATUS_SUCCESSFUL)) {
            throw JournalFailure("download_mismatch")
        }
        return Row(id, status, row.number(DownloadManager.COLUMN_REASON).toInt(),
            row.number(DownloadManager.COLUMN_BYTES_DOWNLOADED_SO_FAR),
            row.number(DownloadManager.COLUMN_TOTAL_SIZE_BYTES))
    }

    private fun Cursor.text(column: String): String? = getString(getColumnIndexOrThrow(column))

    private fun Cursor.number(column: String): Long {
        val index = getColumnIndexOrThrow(column)
        if (isNull(index)) throw JournalFailure("invalid_response")
        return getLong(index)
    }

    private companion object {
        const val MAX_RECOVERY_ROWS = 128
    }
}
