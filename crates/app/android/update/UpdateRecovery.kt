package app.kavi.reader.update

import android.content.Context

/** Actual installed-package facts for recovery; a broadcast or a missing session is not proof. */
internal object UpdateRecovery {
    private const val RELEASE_SIGNER = "40b407cc5dbb9df7de0a8999be23d2105e300219244982a4817141bdd6186974"

    /** Read this installed package and require the one existing distribution identity. */
    fun installed(context: Context): InstalledApp? = runCatching { InstalledApp.read(context) }
        .getOrNull()?.takeIf { it.signers.size == 1 && it.signers[0] == RELEASE_SIGNER }

    /** A separately installed equal or newer version supersedes the pinned candidate. */
    fun covers(installed: InstalledApp?, operation: JournalRecord.Operation): Boolean =
        installed != null && installed.versionCode >= operation.candidate.versionCode

    /** A genuine success callback also needs the exact actual manifest version. */
    fun exact(installed: InstalledApp?, operation: JournalRecord.Operation): Boolean =
        installed != null && installed.versionCode == operation.candidate.versionCode &&
            installed.versionName == operation.candidate.tag.removePrefix("v")
}
