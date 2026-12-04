package app.kavi.reader.update

import org.json.JSONObject

/** An acknowledged journal and an optional non-durable system progress sample. */
internal data class DownloadReport(
    val journal: JournalRecord,
    val progress: UpdateDownload.Progress? = null,
    val checkedRow: Boolean = false
) {
    fun toJson(): JSONObject = JSONObject().put("status", "ok").put("journal", journal.toJson())
        .put("progress", progress?.toJson() ?: JSONObject.NULL).put("checked_row", checkedRow)
}
