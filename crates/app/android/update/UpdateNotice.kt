package app.kavi.reader.update

import org.json.JSONObject

/** Localized notice copy from the foreground Rust UI, retained with one consent. */
internal data class UpdateNotice(
    val channel: String,
    val title: String,
    val downloaded: String,
    val ready: String,
    val confirmation: String,
    val installed: String,
    val alreadyInstalled: String,
    val cancelled: String,
    val failed: String,
) {
    fun toJson(): JSONObject = JSONObject()
        .put("channel", channel).put("title", title).put("downloaded", downloaded).put("ready", ready)
        .put("confirmation", confirmation).put("installed", installed).put("already_installed", alreadyInstalled)
        .put("cancelled", cancelled).put("failed", failed)

    companion object {
        /** Unavailable notice copy never prevents accepting the update. */
        fun fromInput(raw: String): UpdateNotice? {
            if (raw.isEmpty() || raw.length > 4096 || raw.toByteArray(Charsets.UTF_8).size > 4096) return null
            return try { decode(JSONObject(raw)) } catch (_: Exception) { null }
        }

        fun decode(value: JSONObject): UpdateNotice {
            require(value.length() == 9)
            return UpdateNotice(text(value, "channel", 128), text(value, "title", 128),
                text(value, "downloaded", 384), text(value, "ready", 384), text(value, "confirmation", 384),
                text(value, "installed", 384), text(value, "already_installed", 384),
                text(value, "cancelled", 384), text(value, "failed", 384))
        }

        private fun text(value: JSONObject, key: String, maxBytes: Int): String {
            val raw = value.get(key)
            require(raw is String && raw.isNotEmpty() && raw == raw.trim() && raw.length <= maxBytes
                && raw.toByteArray(Charsets.UTF_8).size <= maxBytes && raw.none { Character.isISOControl(it) })
            return raw
        }
    }
}
