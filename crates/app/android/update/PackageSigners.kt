package app.kavi.reader.update

import android.content.pm.PackageInfo
import android.os.Build
import java.security.MessageDigest

/** The current APK signer set, using the same bounds for installed and archive metadata. */
internal object PackageSigners {
    private const val MAX_SIGNERS = 16
    private const val MAX_CERTIFICATE_BYTES = 16 * 1024
    private const val HEX = "0123456789abcdef"

    /** Read actual content signers, not certificate rotation history. */
    @Suppress("DEPRECATION") // API 24-27 still require the legacy signature field.
    fun read(info: PackageInfo): List<String> {
        val signatures = if (Build.VERSION.SDK_INT >= 28) {
            info.signingInfo?.apkContentsSigners
        } else {
            info.signatures
        } ?: throw IllegalStateException("Missing signing identity")
        check(signatures.isNotEmpty() && signatures.size <= MAX_SIGNERS) { "Invalid signer count" }
        val digest = MessageDigest.getInstance("SHA-256")
        val fingerprints = ArrayList<String>(signatures.size)
        for (signature in signatures) {
            val certificate = signature.toByteArray()
            check(certificate.isNotEmpty() && certificate.size <= MAX_CERTIFICATE_BYTES) { "Invalid signing certificate size" }
            val bytes = digest.digest(certificate)
            val hex = CharArray(bytes.size * 2)
            for (index in bytes.indices) {
                val value = bytes[index].toInt() and 0xff
                hex[index * 2] = HEX[value ushr 4]
                hex[index * 2 + 1] = HEX[value and 0xf]
            }
            fingerprints.add(String(hex))
        }
        fingerprints.sort()
        for (index in 1 until fingerprints.size) {
            check(fingerprints[index - 1] != fingerprints[index]) { "Duplicate signing identity" }
        }
        return fingerprints
    }
}
