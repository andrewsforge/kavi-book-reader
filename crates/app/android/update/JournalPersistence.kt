package app.kavi.reader.update

import android.content.Context
import android.content.SharedPreferences
import android.os.Process
import android.system.ErrnoException
import android.system.Os
import android.system.OsConstants
import android.util.Xml
import org.xmlpull.v1.XmlPullParser
import java.io.ByteArrayInputStream
import java.io.File
import java.io.FileInputStream

/** Disk and readback boundary of the serialized native journal owner. */
internal object JournalPersistence {
    private const val PREFERENCES = "kavi_update_transaction"
    private const val KEY = "journal"
    private const val MAX_XML_BYTES = 65536
    private var uncertain = false

    /** The journal owner must reconcile a failed acknowledgement in a new process. */
    fun requireAvailable() {
        if (uncertain) throw JournalFailure("persistence_uncertain")
    }

    /** A missing dedicated file is distinct from an unreadable or unsynced record. */
    fun read(context: Context): JournalRecord? {
        val disk = diskValue(context)
        val stored = try {
            context.getSharedPreferences(PREFERENCES, Context.MODE_PRIVATE).getString(KEY, null)
        } catch (_: Exception) {
            throw JournalFailure("corrupt_state")
        }
        if (stored != disk) throw JournalFailure("corrupt_state")
        return disk?.let(::decodeStored)
    }

    /** Commit only the exact expected previous revision and confirm the actual bytes. */
    fun persist(context: Context, before: JournalRecord?, after: JournalRecord) {
        val payload = after.toJson().toString()
        JournalRecord.decode(payload)
        if (diskValue(context) != before?.toJson()?.toString()) throw JournalFailure("conflict")
        val preferences: SharedPreferences = context.getSharedPreferences(PREFERENCES, Context.MODE_PRIVATE)
        val committed = try {
            preferences.edit().putString(KEY, payload).commit()
        } catch (_: Exception) {
            uncertain = true
            throw JournalFailure("persistence_uncertain")
        }
        if (!committed) {
            // SharedPreferences can already contain the new in-memory value even
            // when disk acknowledgement failed. Never expose it as durable state.
            uncertain = true
            throw JournalFailure("persistence_uncertain")
        }
        try {
            if (diskValue(context) != payload || preferences.getString(KEY, null) != payload) {
                uncertain = true
                throw JournalFailure("persistence_uncertain")
            }
        } catch (_: Exception) {
            uncertain = true
            throw JournalFailure("persistence_uncertain")
        }
    }

    private fun decodeStored(raw: String): JournalRecord = try {
        JournalRecord.decode(raw)
    } catch (failure: JournalFailure) {
        throw failure
    } catch (_: Exception) {
        throw JournalFailure("corrupt_state")
    }

    /** Validate the real file so SharedPreferences' empty-map fallback cannot hide corrupt XML. */
    private fun diskValue(context: Context): String? {
        val directory = File(context.dataDir, "shared_prefs")
        val primary = File(directory, "$PREFERENCES.xml")
        val backup = File(directory, "$PREFERENCES.xml.bak")
        val primarySize = fileSize(primary)
        val backupSize = fileSize(backup)
        val file = if (backupSize != null) backup else primary
        val size = backupSize ?: primarySize ?: return null
        if (size <= 0 || size > MAX_XML_BYTES) throw JournalFailure("corrupt_state")
        return try {
            val buffer = ByteArray(MAX_XML_BYTES + 1)
            var used = 0
            FileInputStream(file).use { input ->
                while (used < buffer.size) {
                    val count = input.read(buffer, used, buffer.size - used)
                    if (count < 0) break
                    used += count
                }
            }
            if (used == 0 || used > MAX_XML_BYTES) throw JournalFailure("corrupt_state")
            val parser = Xml.newPullParser()
            parser.setFeature(XmlPullParser.FEATURE_PROCESS_DOCDECL, false)
            parser.setInput(ByteArrayInputStream(buffer, 0, used), "UTF-8")
            if (parser.nextTag() != XmlPullParser.START_TAG || parser.name != "map" || parser.attributeCount != 0) {
                throw JournalFailure("corrupt_state")
            }
            if (parser.nextTag() != XmlPullParser.START_TAG || parser.name != "string"
                || parser.attributeCount != 1 || parser.getAttributeValue(null, "name") != KEY) {
                throw JournalFailure("corrupt_state")
            }
            val value = parser.nextText()
            if (parser.nextTag() != XmlPullParser.END_TAG || parser.name != "map") throw JournalFailure("corrupt_state")
            var token = parser.nextToken()
            while ((token == XmlPullParser.TEXT || token == XmlPullParser.IGNORABLE_WHITESPACE)
                && parser.isWhitespace) token = parser.nextToken()
            if (token != XmlPullParser.END_DOCUMENT) throw JournalFailure("corrupt_state")
            decodeStored(value)
            value
        } catch (failure: JournalFailure) {
            throw failure
        } catch (_: Exception) {
            throw JournalFailure("corrupt_state")
        }
    }

    private fun fileSize(file: File): Long? {
        val stat = try {
            Os.lstat(file.path)
        } catch (failure: ErrnoException) {
            if (failure.errno == OsConstants.ENOENT) return null
            throw JournalFailure("storage")
        }
        if (!OsConstants.S_ISREG(stat.st_mode) || stat.st_uid != Process.myUid()) {
            throw JournalFailure("corrupt_state")
        }
        return stat.st_size
    }
}
