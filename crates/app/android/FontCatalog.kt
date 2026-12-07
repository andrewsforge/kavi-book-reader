package app.kavi.reader

import android.graphics.fonts.SystemFonts
import android.os.Build
import android.system.Os
import android.system.OsConstants
import android.util.Base64
import android.webkit.JavascriptInterface
import android.webkit.WebView
import org.json.JSONArray
import java.security.MessageDigest

/** System enumeration runs on WebView's Java bridge thread, never on the UI loop. */
class FontCatalog(private val resources: android.content.res.Resources, private val textZoom: Int) {
    @Volatile private var facesRevision: String? = null
    private val imagePartitions = setOf("system", "product", "system_ext", "vendor", "odm")

    /** A missing or unidentifiable renderer must not trust an older layout. */
    @JavascriptInterface
    fun layoutEnvironment(): String? {
        val faces = facesRevision ?: return null
        return environment(faces)
    }

    /** Renderer/configuration identity only; it makes no claim about system font fallback. */
    @JavascriptInterface
    fun residualEnvironment(): String? = environment(null)

    private fun environment(faces: String?): String? {
        if (Build.VERSION.SDK_INT < 29) return null
        return try {
            val provider = WebView.getCurrentWebViewPackage() ?: return null
            if (provider.packageName.isNullOrBlank() || provider.longVersionCode <= 0L ||
                provider.lastUpdateTime <= 0L || Build.FINGERPRINT.isBlank() || Build.FINGERPRINT == Build.UNKNOWN) return null
            val config = resources.configuration
            if (!config.fontScale.isFinite() || config.fontScale <= 0f || config.densityDpi <= 0 || textZoom <= 0) return null
            val weight = if (Build.VERSION.SDK_INT >= 31) config.fontWeightAdjustment else 0
            val values = JSONArray().put(provider.packageName).put(provider.longVersionCode)
                .put(provider.lastUpdateTime).put(Build.FINGERPRINT).put(config.fontScale.toBits())
                .put(config.densityDpi).put(config.locales.toLanguageTags()).put(config.layoutDirection)
                .put(weight).put(textZoom).put(faces)
            digest(values)
        } catch (_: Exception) {
            null
        }
    }

    /** Return distinct picker paths, but retain the identity of every configured native face. */
    @JavascriptInterface
    fun files(): String {
        facesRevision = null
        if (Build.VERSION.SDK_INT < 29) return "null"
        return try {
            val paths = sortedSetOf<String>()
            val instances = ArrayList<String>()
            val partitions = try { Build.getFingerprintedPartitions().associate { it.name to it.fingerprint } }
                catch (_: Exception) { emptyMap() }
            var immutable = partitions.isNotEmpty()
            for (font in SystemFonts.getAvailableFonts()) {
                val path = font.file?.canonicalPath ?: return "null"
                if (paths.add(path) && immutable) {
                    // The public Set<Font> has no ordered family map. Mutable named families can
                    // be remapped without replacing their files; do not infer their identity.
                    immutable = immutableFont(path, partitions)
                }
                if (!immutable) continue
                val axes = JSONArray()
                for (axis in font.axes ?: emptyArray()) {
                    if (!axis.styleValue.isFinite()) return "null"
                    axes.put(JSONArray().put(axis.tag).put(axis.styleValue.toBits()))
                }
                // Preserve axis order and every face (including two settings of the same TTC).
                // Only the unordered outer system font set is canonicalized.
                instances.add(JSONArray().put(path).put(font.ttcIndex).put(font.style.weight)
                    .put(font.style.slant).put(font.localeList.toLanguageTags()).put(axes).toString())
            }
            if (immutable && instances.isNotEmpty()) {
                val images = JSONArray()
                for ((name, fingerprint) in partitions.toSortedMap()) {
                    images.put(JSONArray().put(name).put(fingerprint))
                }
                facesRevision = digest(JSONArray().put(images).put(JSONArray(instances.sorted())))
            }
            JSONArray(paths).toString()
        } catch (_: Exception) {
            android.util.Log.w("KaviFonts", "System font enumeration unavailable")
            "null"
        }
    }

    private fun immutableFont(path: String, images: Map<String, String>): Boolean {
        val partition = path.removePrefix("/").substringBefore('/')
        if (partition !in imagePartitions) return false
        val fingerprint = images[partition] ?: return false
        if (fingerprint.isBlank() || fingerprint == Build.UNKNOWN) return false
        return try {
            (Os.statvfs(path).f_flag and OsConstants.ST_RDONLY.toLong()) != 0L
        } catch (_: Exception) {
            false
        }
    }

    private fun digest(value: JSONArray): String = Base64.encodeToString(
        MessageDigest.getInstance("SHA-256").digest(value.toString().toByteArray(Charsets.UTF_8)),
        Base64.NO_WRAP)
}
