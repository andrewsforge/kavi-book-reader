package app.kavi.reader.update

import android.content.Context
import android.os.Process
import android.system.ErrnoException
import android.system.Os
import android.system.OsConstants
import android.system.StructStat
import java.io.File
import java.io.FileDescriptor
import java.io.FileInputStream
import java.io.FileOutputStream
import java.io.OutputStream

/** Private bytes are addressed only by the journal's operation, never by a supplied path. */
internal class VerifiedArtifact(context: Context, private val operation: JournalRecord.Operation) {
    private val parent = context.noBackupFilesDir.canonicalFile
    private val directory = File(parent, "kavi-update-stage")
    private val pending = File(directory, ".${operation.id}.stage.apk")
    private val published = File(directory, "${operation.id}.apk")

    /** Verify a previously published file or prepare and atomically publish a fresh one. */
    fun prepare(copy: (OutputStream) -> Unit, inspect: (File) -> Unit) {
        if (stat(directory) == null) {
            Os.mkdir(directory.path, MODE_DIRECTORY)
            syncDirectory(parent)
        }
        requireDirectory()
        val existing = stat(published)
        if (existing != null) {
            check()
            inspect(published)
            requireSameFile(published, existing)
            syncDirectory(directory)
            return
        }
        removeFile(pending)
        try {
            val flags = OsConstants.O_WRONLY or OsConstants.O_CREAT or OsConstants.O_EXCL
            val prepared = withDescriptor(pending, flags, MODE_FILE) { descriptor ->
                FileOutputStream(descriptor).use { output ->
                    copy(output)
                    validateFile(Os.fstat(descriptor))
                    Os.fchmod(descriptor, MODE_READONLY)
                    Os.fsync(descriptor)
                    Os.fstat(descriptor)
                }
            }
            requireSameFile(pending, prepared)
            verifySealed(pending, null)
            inspect(pending)
            requireSameFile(pending, prepared)
            // Only the serialized native journal owner creates this operation's files.
            if (stat(published) != null) throw RejectedApk("verification_storage")
            Os.rename(pending.path, published.path)
            syncDirectory(directory)
        } finally {
            removeFile(pending)
        }
    }

    /** Bind archive inspection and a later stream to the exact sealed private inode. */
    fun <T> inspectReady(inspect: (File) -> T): Pair<StructStat, T> {
        requireDirectory()
        val stamp = stat(published) ?: throw RejectedApk("verification_storage")
        validateFile(stamp)
        if ((stamp.st_mode and MODE_ACCESS) != MODE_READONLY || stamp.st_size != operation.candidate.size) {
            throw RejectedApk("verification_storage")
        }
        val result = inspect(published)
        requireReady(stamp)
        return stamp to result
    }

    /** Confirm that the sealed file has not changed since its verified stream. */
    fun requireReady(stamp: StructStat) {
        requireDirectory()
        requireSameFile(published, stamp)
    }

    /** Rehash while writing to a private Android session, not a second local copy. */
    fun check(output: OutputStream? = null, stamp: StructStat? = null) {
        requireDirectory()
        verifySealed(published, output, stamp)
        if (stamp != null) requireReady(stamp)
    }

    private fun verifySealed(file: File, output: OutputStream?, stamp: StructStat? = null) {
        withDescriptor(file, OsConstants.O_RDONLY or OsConstants.O_NONBLOCK, 0) { descriptor ->
            val value = Os.fstat(descriptor)
            validateFile(value)
            if ((value.st_mode and MODE_ACCESS) != MODE_READONLY || (stamp != null && !sameFile(stamp, value))) {
                throw RejectedApk("verification_storage")
            }
            FileInputStream(descriptor).use { input -> ApkBytes.check(input, operation.candidate, output) }
        }
    }

    /** Clean only this operation's regular private files, never a directory tree. */
    fun clear() {
        if (stat(directory) == null) return
        requireDirectory()
        removeFile(pending)
        removeFile(published)
        // A previous attempt can have removed the names without syncing the directory.
        syncDirectory(directory)
    }

    private fun requireDirectory() {
        val value = stat(directory) ?: throw RejectedApk("verification_storage")
        if (!OsConstants.S_ISDIR(value.st_mode) || value.st_uid != Process.myUid()
            || (value.st_mode and MODE_OTHER) != 0 || directory.canonicalFile != directory) {
            throw RejectedApk("verification_storage")
        }
    }

    private fun validateFile(value: StructStat) {
        if (!OsConstants.S_ISREG(value.st_mode) || value.st_uid != Process.myUid()
            || (value.st_mode and MODE_OTHER) != 0) throw RejectedApk("verification_storage")
    }

    private fun requireSameFile(file: File, before: StructStat) {
        val after = stat(file) ?: throw RejectedApk("verification_storage")
        validateFile(after)
        if (!sameFile(before, after)) throw RejectedApk("verification_storage")
    }

    private fun sameFile(before: StructStat, after: StructStat): Boolean =
        before.st_dev == after.st_dev && before.st_ino == after.st_ino && before.st_size == after.st_size
            && before.st_mode == after.st_mode && before.st_uid == after.st_uid
            && before.st_mtime == after.st_mtime && before.st_ctime == after.st_ctime

    private fun removeFile(file: File) {
        val value = stat(file) ?: return
        validateFile(value)
        if (!file.delete()) throw RejectedApk("verification_storage")
    }

    private fun stat(file: File): StructStat? = try {
        Os.lstat(file.path)
    } catch (failure: ErrnoException) {
        if (failure.errno == OsConstants.ENOENT) null else throw failure
    }

    private fun syncDirectory(file: File) {
        withDescriptor(file, OsConstants.O_RDONLY or OsConstants.O_NONBLOCK, 0) { descriptor ->
            if (!OsConstants.S_ISDIR(Os.fstat(descriptor).st_mode)) throw RejectedApk("verification_storage")
            Os.fsync(descriptor)
        }
    }

    private fun <T> withDescriptor(file: File, access: Int, mode: Int, run: (FileDescriptor) -> T): T {
        val descriptor = Os.open(file.path, access or OsConstants.O_NOFOLLOW or OsConstants.O_CLOEXEC, mode)
        try {
            return run(descriptor)
        } finally {
            if (descriptor.valid()) Os.close(descriptor)
        }
    }

    private companion object {
        const val MODE_DIRECTORY = 448 // 0700
        const val MODE_FILE = 384 // 0600
        const val MODE_READONLY = 256 // 0400
        const val MODE_OTHER = 63 // 0077
        const val MODE_ACCESS = 4095 // 07777
    }
}
