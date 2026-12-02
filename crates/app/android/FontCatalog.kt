package app.kavi.reader

import android.os.Build
import android.webkit.JavascriptInterface
import org.json.JSONArray

/** System enumeration runs on WebView's Java bridge thread, never on the UI loop. */
class FontCatalog {
    @JavascriptInterface
    fun files(): String {
        if (Build.VERSION.SDK_INT < 29) return "null"
        return try {
            val paths = android.graphics.fonts.SystemFonts.getAvailableFonts()
                .mapNotNull { it.file?.canonicalPath }.distinct().sorted()
            JSONArray(paths).toString()
        } catch (error: Exception) {
            android.util.Log.w("KaviFonts", "System font enumeration unavailable")
            "null"
        }
    }
}
