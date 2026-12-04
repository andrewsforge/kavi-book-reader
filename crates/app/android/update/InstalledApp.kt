package app.kavi.reader.update

import android.content.Context
import android.content.pm.PackageManager
import android.os.Build
import org.json.JSONArray
import org.json.JSONObject

/** Bounded metadata for this installed package, read only on the owned worker. */
internal data class InstalledApp private constructor(
    val packageName: String,
    val versionName: String,
    val versionCode: Long,
    val runtimeSdk: Int,
    val minSdk: Int,
    val targetSdk: Int,
    val signers: List<String>
) {
    /** Serialize only the updater's public package identity contract. */
    fun toJson(): JSONObject = JSONObject()
        .put("package_name", packageName)
        .put("version_name", versionName)
        .put("version_code", versionCode)
        .put("runtime_sdk", runtimeSdk)
        .put("min_sdk", minSdk)
        .put("target_sdk", targetSdk)
        .put("signers", JSONArray(signers))

    companion object {
        /** Resolve the application's own package; no caller-selected package is accepted. */
        @Suppress("DEPRECATION") // API 24-27 still require the legacy package/signature fields.
        fun read(context: Context): InstalledApp {
            val application = context.applicationContext
            val packageName = application.packageName
            require(packageName == "app.kavi.reader") { "Unexpected application package" }
            val flags = if (Build.VERSION.SDK_INT >= 28) {
                PackageManager.GET_SIGNING_CERTIFICATES
            } else {
                PackageManager.GET_SIGNATURES
            }
            val manager = application.packageManager
            val info = if (Build.VERSION.SDK_INT >= 33) {
                manager.getPackageInfo(packageName, PackageManager.PackageInfoFlags.of(flags.toLong()))
            } else {
                manager.getPackageInfo(packageName, flags)
            }
            val versionName = requireNotNull(info.versionName) { "Missing installed version name" }
            require(versionName.isNotEmpty() && versionName.length <= 128 &&
                versionName.toByteArray(Charsets.UTF_8).size <= 128 &&
                versionName.trim() == versionName &&
                versionName.none { Character.isISOControl(it) }) { "Invalid installed version name" }
            val versionCode = if (Build.VERSION.SDK_INT >= 28) info.longVersionCode else info.versionCode.toLong()
            require(versionCode >= 0) { "Invalid installed version code" }
            val fingerprints = PackageSigners.read(info)
            val appInfo = application.applicationInfo
            require(appInfo.minSdkVersion >= 24 && appInfo.minSdkVersion <= Build.VERSION.SDK_INT &&
                appInfo.targetSdkVersion > 0) { "Invalid installed SDK metadata" }
            return InstalledApp(packageName, versionName, versionCode, Build.VERSION.SDK_INT,
                appInfo.minSdkVersion, appInfo.targetSdkVersion, fingerprints)
        }
    }
}
