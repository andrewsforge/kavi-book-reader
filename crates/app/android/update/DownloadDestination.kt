package app.kavi.reader.update

import android.content.Context
import android.net.Uri
import android.os.Environment
import android.os.StatFs
import android.system.ErrnoException
import android.system.Os
import android.system.OsConstants
import android.system.StructStat
import java.io.File

/** The one app-specific destination derived from a validated native operation. */
internal class DownloadDestination(context: Context, operationId: String) {
    private val base = context.getExternalFilesDir(Environment.DIRECTORY_DOWNLOADS)?.canonicalFile
        ?: throw JournalFailure("storage")
    private val directory = File(base, "kavi-reader-updates")
    private val file = File(directory, "$operationId.apk")
    val uri: Uri = Uri.fromFile(file)

    /** Prepare a fresh app-owned location without overwriting an existing file. */
    fun prepare(size: Long) {
        if (stat(directory) == null && !directory.mkdir() && stat(directory) == null) {
            throw JournalFailure("storage")
        }
        if (!directoryReady() || stat(file) != null) throw JournalFailure("download_mismatch")
        if (StatFs(directory.path).availableBytes < size) throw JournalFailure("download_space")
    }

    /** Read actual file size for a successful system row; never follow a symlink. */
    fun size(): Long? {
        if (!directoryReady()) return null
        val value = stat(file) ?: return null
        if (!OsConstants.S_ISREG(value.st_mode)) throw JournalFailure("download_mismatch")
        return value.st_size
    }

    private fun directoryReady(): Boolean {
        val value = stat(directory) ?: return false
        if (!OsConstants.S_ISDIR(value.st_mode) || directory.canonicalFile != directory) {
            throw JournalFailure("download_mismatch")
        }
        return true
    }

    private fun stat(path: File): StructStat? = try {
        Os.lstat(path.path)
    } catch (error: ErrnoException) {
        if (error.errno == OsConstants.ENOENT) null else throw JournalFailure("storage")
    }
}
