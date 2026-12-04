package app.kavi.reader.update

import android.os.Build
import java.io.DataInputStream
import java.io.File
import java.io.IOException
import java.io.RandomAccessFile
import java.util.zip.ZipFile

/** Bound archive inventory before giving the immutable private file to package parsing. */
internal object ApkZip {
    private const val END_BYTES = 22
    private const val TAIL_BYTES = END_BYTES + 65535
    private const val MAX_ENTRIES = 8192
    private const val MAX_DIRECTORY_BYTES = 4L * 1024 * 1024
    private const val MAX_LIBRARY_BYTES = 512L * 1024 * 1024
    private const val MAX_MANIFEST_BYTES = 1024L * 1024
    private const val MAX_RESOURCES_BYTES = 32L * 1024 * 1024
    private const val END_SIGNATURE = 0x06054b50L

    /** Require the application's native entry point for at least one supported device ABI. */
    fun check(file: File) {
        try {
            val expected = directoryEntries(file)
            ZipFile(file).use { archive ->
                val manifest = archive.getEntry("AndroidManifest.xml")
                val resources = archive.getEntry("resources.arsc")
                if (archive.size() != expected || manifest == null || manifest.isDirectory
                    || manifest.size !in 1..MAX_MANIFEST_BYTES
                    || (resources != null && (resources.isDirectory || resources.size !in 1..MAX_RESOURCES_BYTES))) {
                    throw RejectedApk("verification_failed")
                }
                if (!Build.SUPPORTED_ABIS.any { abi -> matchesLibrary(archive, abi) }) {
                    throw RejectedApk("verification_abi")
                }
            }
        } catch (_: IOException) {
            throw RejectedApk("verification_failed")
        }
    }

    private fun matchesLibrary(archive: ZipFile, abi: String): Boolean {
        val machine = when (abi) {
            "arm64-v8a" -> 183
            "x86_64" -> 62
            else -> return false
        }
        val entry = archive.getEntry("lib/$abi/libmain.so") ?: return false
        val header = ByteArray(20)
        if (entry.isDirectory || entry.size !in header.size.toLong()..MAX_LIBRARY_BYTES) return false
        DataInputStream(archive.getInputStream(entry)).use { it.readFully(header) }
        // Both distributed ABIs use a 64-bit, little-endian ELF shared object.
        return header[0].toInt() == 0x7f && header[1].toInt() == 0x45
            && header[2].toInt() == 0x4c && header[3].toInt() == 0x46
            && header[4].toInt() == 2 && header[5].toInt() == 1 && header[6].toInt() == 1
            && unsigned16(header, 16) == 3 && unsigned16(header, 18) == machine
    }

    // APKs here are single-disk, non-ZIP64 archives; the signing block precedes the directory.
    private fun directoryEntries(file: File): Int = RandomAccessFile(file, "r").use { archive ->
        val size = archive.length()
        if (size < END_BYTES) throw RejectedApk("verification_failed")
        val tail = ByteArray(minOf(size, TAIL_BYTES.toLong()).toInt())
        val tailStart = size - tail.size
        archive.seek(tailStart)
        archive.readFully(tail)
        for (index in tail.size - END_BYTES downTo 0) {
            if (unsigned32(tail, index) != END_SIGNATURE
                || tail.size - index - END_BYTES != unsigned16(tail, index + 20)) continue
            val entries = unsigned16(tail, index + 10)
            val directoryBytes = unsigned32(tail, index + 12)
            val directoryOffset = unsigned32(tail, index + 16)
            if (unsigned16(tail, index + 4) != 0 || unsigned16(tail, index + 6) != 0
                || unsigned16(tail, index + 8) != entries || entries !in 1..MAX_ENTRIES
                || directoryBytes !in 1..MAX_DIRECTORY_BYTES
                || directoryOffset + directoryBytes != tailStart + index) {
                throw RejectedApk("verification_failed")
            }
            return@use entries
        }
        throw RejectedApk("verification_failed")
    }

    private fun unsigned16(bytes: ByteArray, offset: Int): Int =
        (bytes[offset].toInt() and 0xff) or ((bytes[offset + 1].toInt() and 0xff) shl 8)

    private fun unsigned32(bytes: ByteArray, offset: Int): Long =
        unsigned16(bytes, offset).toLong() or (unsigned16(bytes, offset + 2).toLong() shl 16)
}
