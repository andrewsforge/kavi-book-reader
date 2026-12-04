package app.kavi.reader.update

import android.content.Context
import android.content.pm.PackageManager
import android.os.Build
import android.os.ParcelFileDescriptor
import java.io.File

/** Stage exact owned bytes and compare their parsed identity to consent and this installation. */
internal object ApkVerification {
    /** A successful preflight is not a replacement for Android's eventual install verification. */
    fun stage(context: Context, operation: JournalRecord.Operation) {
        val installed = InstalledApp.read(context)
        if (operation.candidate.versionCode <= installed.versionCode) throw RejectedApk("verification_obsolete")
        val id = operation.downloadId ?: throw RejectedApk("verification_source")
        val artifact = VerifiedArtifact(context, operation)
        artifact.prepare(copy = { output ->
            val source = UpdateDownload(context, operation).openCompleted(id)
            ParcelFileDescriptor.AutoCloseInputStream(source).use { input ->
                ApkBytes.check(input, operation.candidate, output)
            }
        }, inspect = { file -> inspectArchive(context, file, operation.candidate, InstalledApp.read(context)) })
    }

    /** Return the target SDK from the actual standalone APK, not from release metadata. */
    @Suppress("DEPRECATION") // API 24-27 still require the legacy package/signature fields.
    fun inspectArchive(context: Context, file: File, candidate: JournalRecord.Candidate, installed: InstalledApp): Int {
        ApkZip.check(file)
        val manager = context.packageManager
        val flags = if (Build.VERSION.SDK_INT >= 28) PackageManager.GET_SIGNING_CERTIFICATES else PackageManager.GET_SIGNATURES
        val archive = if (Build.VERSION.SDK_INT >= 33) {
            manager.getPackageArchiveInfo(file.path, PackageManager.PackageInfoFlags.of(flags.toLong()))
        } else {
            manager.getPackageArchiveInfo(file.path, flags)
        } ?: throw RejectedApk("verification_failed")
        if (archive.packageName != installed.packageName || !archive.splitNames.isNullOrEmpty()) {
            throw RejectedApk("verification_package")
        }
        val version = if (Build.VERSION.SDK_INT >= 28) archive.longVersionCode else archive.versionCode.toLong()
        if (version <= installed.versionCode) throw RejectedApk("verification_obsolete")
        if (version != candidate.versionCode || archive.versionName != candidate.tag.removePrefix("v")) {
            throw RejectedApk("verification_version")
        }
        val app = archive.applicationInfo ?: throw RejectedApk("verification_sdk")
        if (app.minSdkVersion !in 1..installed.runtimeSdk || app.targetSdkVersion <= 0) {
            throw RejectedApk("verification_sdk")
        }
        val signers = try {
            PackageSigners.read(archive)
        } catch (_: IllegalStateException) {
            throw RejectedApk("verification_signer")
        }
        if (signers != installed.signers) throw RejectedApk("verification_signer")
        return app.targetSdkVersion
    }
}

/** A bounded staging rejection; never includes paths, archive content or exception text. */
internal class RejectedApk(val outcome: String) : Exception(outcome)
