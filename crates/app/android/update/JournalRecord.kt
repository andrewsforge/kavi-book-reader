package app.kavi.reader.update

import org.json.JSONObject

/** Native-owned transaction schema; Rust receives snapshots but never supplies job state. */
internal data class JournalRecord(
    val revision: Long,
    val generation: Long,
    val operation: Operation?
) {
    enum class Phase(val wire: String, val terminal: Boolean = false) {
        ACCEPTED("accepted"), PERMISSION("permission"), ENQUEUEING("enqueueing"), DOWNLOADING("downloading"),
        DOWNLOADED("downloaded"), CANCELLING_DOWNLOAD("cancelling_download"),
        VERIFYING("verifying"), READY("ready"), CREATING_SESSION("creating_session"), STAGING("staging"),
        CHECKPOINTING("checkpointing"), COMMITTING("committing"),
        CONFIRMATION("confirmation"), UNKNOWN("unknown"),
        INSTALLED("installed", true), CANCELLED("cancelled", true), FAILED("failed", true)
    }

    /** Exact release identity; stable download URLs are derived from the fixed source. */
    data class Candidate(
        val releaseId: Long,
        val assetId: Long,
        val tag: String,
        val versionCode: Long,
        val size: Long,
        val sha256: String
    ) {
        fun toJson(): JSONObject = JSONObject()
            .put("release_id", releaseId).put("asset_id", assetId).put("tag", tag)
            .put("version_code", versionCode).put("size", size).put("sha256", sha256)
    }

    /** A terminal receipt is evidence, never authority to replay an external action. */
    data class Receipt(val outcome: String, val atMs: Long) {
        fun toJson(): JSONObject = JSONObject().put("outcome", outcome).put("at_ms", atMs)
    }

    /** One accepted operation with native-generated identity and optional actual OS IDs. */
    data class Operation(
        val id: String,
        val generation: Long,
        val candidate: Candidate,
        val consentAtMs: Long,
        val phase: Phase,
        val downloadId: Long?,
        val sessionId: Int?,
        val receipt: Receipt?,
        val enqueueBootCount: Int? = null,
        val sessionBootCount: Int? = null,
        val installSuccessReported: Boolean = false,
        val notice: UpdateNotice? = null
    ) {
        fun toJson(): JSONObject = JSONObject()
            .put("id", id).put("generation", generation).put("candidate", candidate.toJson())
            .put("consent", true).put("consent_at_ms", consentAtMs).put("phase", phase.wire)
            .put("download_id", downloadId ?: JSONObject.NULL)
            .put("session_id", sessionId ?: JSONObject.NULL)
            .put("receipt", receipt?.toJson() ?: JSONObject.NULL)
            .also {
                if (enqueueBootCount != null) it.put("enqueue_boot_count", enqueueBootCount)
                if (sessionBootCount != null) it.put("session_boot_count", sessionBootCount)
                if (installSuccessReported) it.put("install_success_reported", true)
                if (notice != null) it.put("notice", notice.toJson())
            }
    }

    fun toJson(): JSONObject = JSONObject().put("schema", 1).put("revision", revision)
        .put("generation", generation).put("operation", operation?.toJson() ?: JSONObject.NULL)

    companion object {
        const val MAX_BYTES = 8192
        private val receiptOutcomes = setOf("installed", "already_installed", "cancelled", "permission_denied",
            "download_failed", "download_space", "download_missing", "download_size", "download_obsolete",
            "verification_failed", "verification_source", "verification_size", "verification_digest",
            "verification_package", "verification_version", "verification_obsolete", "verification_sdk",
            "verification_abi", "verification_signer", "verification_storage", "checkpoint_failed", "install_failed",
            "install_blocked", "install_space", "install_incompatible", "install_conflict", "install_interrupted", "storage_failed")

        fun empty(): JournalRecord = JournalRecord(0, 0, null)

        /** Require an exact schema and bounded canonical encoding for durable records. */
        fun decode(raw: String): JournalRecord {
            bounded(raw, MAX_BYTES)
            val value = JSONObject(raw)
            if (number(value, "schema") != 1L) throw JournalFailure("state_schema")
            keys(value, setOf("schema", "revision", "generation", "operation"))
            val revision = number(value, "revision")
            val generation = number(value, "generation")
            require(revision >= generation) { "Invalid native revision ordering" }
            val operation = if (value.isNull("operation")) null else operation(value.getJSONObject("operation"), generation)
            if (generation == 0L) {
                require(revision == 0L)
            } else {
                val previous = Math.multiplyExact(generation - 1L, 3L)
                val writes = if (operation == null) 3L else if (operation.phase.terminal) 2L else 1L
                val minimum = Math.addExact(previous, writes)
                require(revision >= minimum) { "Unreachable native journal revision" }
            }
            val record = JournalRecord(revision, generation, operation)
            require(record.toJson().toString() == raw) { "Noncanonical native journal" }
            return record
        }

        /** Validate a caller's immutable candidate, not an arbitrary URL or journal patch. */
        fun candidate(raw: String): Candidate {
            bounded(raw, 2048)
            val candidate = candidate(JSONObject(raw))
            require(candidate.toJson().toString() == raw) { "Noncanonical candidate input" }
            return candidate
        }

        private fun candidate(value: JSONObject): Candidate {
            keys(value, setOf("release_id", "asset_id", "tag", "version_code", "size", "sha256"))
            val release = number(value, "release_id")
            val asset = number(value, "asset_id")
            val tag = text(value, "tag", 64)
            val code = number(value, "version_code")
            val size = number(value, "size")
            val digest = text(value, "sha256", 64)
            require(release > 0 && asset > 0 && size in 1..536870912L)
            require(digest.length == 64 && digest.all { it in '0'..'9' || it in 'a'..'f' })
            val pieces = tag.removePrefix("v").split('.')
            require(tag.startsWith("v") && pieces.size == 3)
            require(pieces.all { it.isNotEmpty() && (it.length == 1 || it[0] != '0') && it.all { c -> c in '0'..'9' } })
            val major = pieces[0].toLongOrNull() ?: throw IllegalArgumentException("Invalid release version")
            val minor = pieces[1].toLongOrNull() ?: throw IllegalArgumentException("Invalid release version")
            val patch = pieces[2].toLongOrNull() ?: throw IllegalArgumentException("Invalid release version")
            require(minor < 100 && patch < 100 && major <= Int.MAX_VALUE.toLong() / 10000)
            val expected = major * 10000 + minor * 100 + patch
            require(expected <= Int.MAX_VALUE && code == expected)
            return Candidate(release, asset, tag, code, size, digest)
        }

        private fun operation(value: JSONObject, expectedGeneration: Long): Operation {
            val fields = mutableSetOf("id", "generation", "candidate", "consent", "consent_at_ms", "phase", "download_id", "session_id", "receipt")
            val bootCounts = listOf("enqueue_boot_count", "session_boot_count").map { name ->
                if (!value.has(name)) null else {
                    fields.add(name)
                    number(value, name).also { require(it <= Int.MAX_VALUE) }.toInt()
                }
            }
            val (enqueueBoot, sessionBoot) = bootCounts
            val reported = value.has("install_success_reported")
            if (reported) {
                fields.add("install_success_reported")
                require(value.get("install_success_reported") == true)
            }
            val notice = if (value.has("notice")) {
                fields.add("notice")
                UpdateNotice.decode(value.getJSONObject("notice"))
            } else null
            keys(value, fields)
            val id = text(value, "id", 32)
            val generation = number(value, "generation")
            require(id.length == 32 && id.all { it in '0'..'9' || it in 'a'..'f' })
            require(generation > 0 && generation == expectedGeneration && value.get("consent") == true)
            val phaseName = text(value, "phase", 32)
            val phase = Phase.values().firstOrNull { it.wire == phaseName }
                ?: throw IllegalArgumentException("Unknown native operation phase")
            val download = if (value.isNull("download_id")) null else number(value, "download_id").also { require(it > 0) }
            val session = if (value.isNull("session_id")) null else number(value, "session_id").also { require(it in 1..Int.MAX_VALUE.toLong()) }.toInt()
            val receipt = if (value.isNull("receipt")) null else receipt(value.getJSONObject("receipt"), phase)
            require(phase.terminal == (receipt != null))
            if (receipt?.outcome == "installed") require(download != null && session != null)
            if (reported) {
                require(download != null && session != null)
                require(phase == Phase.UNKNOWN || (phase == Phase.INSTALLED && receipt?.outcome == "already_installed"))
            }
            require(enqueueBoot == null || phase == Phase.ENQUEUEING)
            require(sessionBoot == null || phase == Phase.CREATING_SESSION || phase == Phase.COMMITTING
                || phase == Phase.CONFIRMATION || phase == Phase.UNKNOWN)
            when (phase) {
                Phase.ACCEPTED, Phase.PERMISSION, Phase.ENQUEUEING -> require(download == null && session == null)
                Phase.DOWNLOADING, Phase.DOWNLOADED, Phase.CANCELLING_DOWNLOAD, Phase.VERIFYING,
                Phase.READY, Phase.CREATING_SESSION -> require(download != null && session == null)
                Phase.STAGING, Phase.CHECKPOINTING, Phase.COMMITTING, Phase.CONFIRMATION, Phase.UNKNOWN -> require(download != null && session != null)
                else -> Unit
            }
            return Operation(id, generation, candidate(value.getJSONObject("candidate")), number(value, "consent_at_ms"),
                phase, download, session, receipt, enqueueBoot, sessionBoot, reported, notice)
        }

        private fun receipt(value: JSONObject, phase: Phase): Receipt {
            keys(value, setOf("outcome", "at_ms"))
            val outcome = text(value, "outcome", 64)
            require(outcome in receiptOutcomes)
            when (phase) {
                Phase.INSTALLED -> require(outcome == "installed" || outcome == "already_installed")
                Phase.CANCELLED -> require(outcome == "cancelled")
                Phase.FAILED -> require(outcome != "installed" && outcome != "already_installed" && outcome != "cancelled")
                else -> throw IllegalArgumentException("Unexpected native receipt")
            }
            return Receipt(outcome, number(value, "at_ms"))
        }

        private fun number(value: JSONObject, key: String): Long {
            val raw = value.get(key)
            require(raw is Int || raw is Long) { "Expected integral native journal value" }
            return (raw as Number).toLong().also { require(it >= 0) }
        }

        private fun text(value: JSONObject, key: String, maximum: Int): String {
            val raw = value.get(key)
            require(raw is String && raw.isNotEmpty() && raw.length <= maximum)
            require(raw.all { it.code in 0x20..0x7e })
            return raw
        }

        private fun keys(value: JSONObject, expected: Set<String>) {
            require(value.length() == expected.size && expected.all { value.has(it) }) { "Unexpected native journal fields" }
        }

        private fun bounded(raw: String, maximum: Int) {
            require(raw.isNotEmpty() && raw.length <= maximum && raw.toByteArray(Charsets.UTF_8).size <= maximum)
            var depth = 0
            var quoted = false
            var escaped = false
            for (character in raw) {
                if (quoted) {
                    if (escaped) escaped = false
                    else if (character == '\\') escaped = true
                    else if (character == '"') quoted = false
                } else {
                    when (character) {
                        '"' -> quoted = true
                        '{', '[' -> { depth += 1; require(depth <= 16) }
                        '}', ']' -> { depth -= 1; require(depth >= 0) }
                    }
                }
            }
            require(!quoted && depth == 0)
        }
    }
}

/** A bounded native persistence category without XML, JSON, paths or exception text. */
internal class JournalFailure(val code: String) : Exception(code)
