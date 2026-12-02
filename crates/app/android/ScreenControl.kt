package app.kavi.reader

import android.app.Activity
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.provider.Settings
import android.view.WindowManager

/**
 * Screen-blanking control from Rust (P-011): keep the screen on via the
 * FLAG_KEEP_SCREEN_ON flag, overriding the system timeout while the user reads.
 * addFlags/clearFlags on the window must be called on the UI thread — hence
 * runOnUiThread (the JNI call from Rust arrives on a non-UI Dioxus thread).
 */
object ScreenControl {
    @JvmStatic
    fun setKeepScreenOn(activity: Activity, on: Boolean) {
        activity.runOnUiThread {
            val flag = WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON
            if (on) {
                activity.window.addFlags(flag)
            } else {
                activity.window.clearFlags(flag)
            }
        }
    }

    /**
     * Hardware brightness of the reader window (P-013): get attributes → change ONLY
     * the screenBrightness field → set, so as NOT to wipe the window flags (incl.
     * FLAG_KEEP_SCREEN_ON). v in 0.0..1.0 (0.0 = hardware minimum backlight);
     * v < 0 → BRIGHTNESS_OVERRIDE_NONE (return control to the system brightness).
     */
    @JvmStatic
    fun setBrightness(activity: Activity, v: Float) {
        activity.runOnUiThread {
            val lp = activity.window.attributes
            lp.screenBrightness = if (v < 0f) {
                WindowManager.LayoutParams.BRIGHTNESS_OVERRIDE_NONE
            } else {
                v.coerceIn(0f, 1f)
            }
            activity.window.attributes = lp
        }
    }

    /** Current system brightness as a 0.0..1.0 hardware value. */
    @JvmStatic
    fun getSystemBrightness(activity: Activity): Float {
        return try {
            Settings.System.getInt(activity.contentResolver, Settings.System.SCREEN_BRIGHTNESS)
                .toFloat()
                .div(255f)
                .coerceIn(0f, 1f)
        } catch (_: Settings.SettingNotFoundException) {
            0.5f
        }
    }

    /**
     * Read the system clipboard (P-013): a native workaround for the selection
     * floating toolbar (copy/paste) not launching in the Chromium WebView of the
     * Dioxus+wry stack. Returns the clipboard text or "" — Rust inserts it into the
     * active form field.
     */
    @JvmStatic
    fun getClipText(activity: Activity): String {
        val cm = activity.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
        val clip = cm.primaryClip
        return if (clip != null && clip.itemCount > 0) {
            clip.getItemAt(0).coerceToText(activity).toString()
        } else {
            ""
        }
    }

    /** Write text to the system clipboard (on the UI thread — an API requirement). */
    @JvmStatic
    fun setClipText(activity: Activity, text: String) {
        activity.runOnUiThread {
            val cm = activity.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
            cm.setPrimaryClip(ClipData.newPlainText("kavi", text))
        }
    }
}
