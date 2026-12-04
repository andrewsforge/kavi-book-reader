package app.kavi.reader.update

import android.system.Os
import android.system.OsConstants
import java.io.FileInputStream
import java.io.OutputStream
import java.security.MessageDigest

/** Check the exact bytes while reading or copying an already opened regular file. */
internal object ApkBytes {
    private const val BUFFER_BYTES = 128 * 1024
    private const val HEX = "0123456789abcdef"

    /** The caller owns both streams; a failed check never authorizes publishing the output. */
    fun check(input: FileInputStream, candidate: JournalRecord.Candidate, output: OutputStream? = null) {
        val descriptor = input.fd
        val before = Os.fstat(descriptor)
        if (!OsConstants.S_ISREG(before.st_mode) || before.st_size != candidate.size) {
            throw RejectedApk("verification_size")
        }
        val buffer = ByteArray(BUFFER_BYTES)
        val digest = MessageDigest.getInstance("SHA-256")
        var remaining = candidate.size
        while (remaining > 0) {
            val count = input.read(buffer, 0, minOf(remaining, buffer.size.toLong()).toInt())
            if (count <= 0) throw RejectedApk("verification_size")
            digest.update(buffer, 0, count)
            output?.write(buffer, 0, count)
            remaining -= count.toLong()
        }
        if (input.read() != -1) throw RejectedApk("verification_size")
        val after = Os.fstat(descriptor)
        if (before.st_dev != after.st_dev || before.st_ino != after.st_ino || before.st_size != after.st_size
            || before.st_mtime != after.st_mtime || before.st_ctime != after.st_ctime) {
            throw RejectedApk("verification_size")
        }
        for ((index, byte) in digest.digest().withIndex()) {
            val value = byte.toInt() and 0xff
            if (candidate.sha256[2 * index] != HEX[value ushr 4]
                || candidate.sha256[2 * index + 1] != HEX[value and 0xf]) {
                throw RejectedApk("verification_digest")
            }
        }
    }
}
