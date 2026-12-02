package dev.dioxus.main

typealias BuildConfig = app.kavi.reader.BuildConfig

/**
 * dx generates a bare `class MainActivity : WryActivity()`. We replace it (the
 * build script copies this over the generated file after `dx`) to disable
 * AppCompat's interception of the WebView's native action mode.
 *
 * By default AppCompatActivity swallows the WebView's native action mode and
 * tries to show its own contextual action bar — which has nowhere to render in
 * our fullscreen/NoActionBar theme, so the copy/paste/select-all toolbar never
 * appears on text selection in inputs (the SMB-library form). Disabling it makes
 * the WebView use the NATIVE floating selection toolbar (API 23+).
 */
class MainActivity : WryActivity() {
    private var rotationSurface: app.kavi.reader.UiRotation? = null
    private var restoredQuarterTurns = 0
    private var deletionWebView: android.webkit.WebView? = null
    private var readerResumed = false
    private val deletionBack = object : androidx.activity.OnBackPressedCallback(false) {
        override fun handleOnBackPressed() {
            deletionWebView?.evaluateJavascript(
                "document.querySelector('dialog[open]')?.dispatchEvent(new Event('cancel',{cancelable:true}));",
                null
            )
        }
    }
    override val handleBackNavigation: Boolean
        get() = !deletionBack.isEnabled

    /** The native back owner is active only while a reader-owned modal is shown. */
    inner class DeletionBackBridge {
        @android.webkit.JavascriptInterface
        fun setActive(active: Boolean) {
            runOnUiThread { deletionBack.isEnabled = active }
        }
    }

    override fun onCreate(savedInstanceState: android.os.Bundle?) {
        restoredQuarterTurns = savedInstanceState?.getInt("kavi.ui.quarterTurns", 0) ?: 0
        delegate.setHandleNativeActionModesEnabled(false)
        super.onCreate(savedInstanceState)
        onBackPressedDispatcher.addCallback(this, deletionBack)
    }

    override fun onWebViewCreate(webView: android.webkit.WebView) {
        super.onWebViewCreate(webView)
        rotationSurface?.close()
        rotationSurface = app.kavi.reader.UiRotation(this, webView, restoredQuarterTurns)
        rotationSurface?.setActive(readerResumed && window.decorView.hasWindowFocus())
        deletionWebView = webView
        webView.addJavascriptInterface(DeletionBackBridge(), "KaviDeletionBack")
        webView.addJavascriptInterface(app.kavi.reader.FontCatalog(), "KaviFonts")
    }

    /** Wry installs this WebView after onWebViewCreate; wrap it exactly once. */
    override fun setContentView(view: android.view.View) {
        val surface = rotationSurface
        super.setContentView(if (surface != null && surface.owns(view)) surface else view)
    }

    override fun onSaveInstanceState(outState: android.os.Bundle) {
        outState.putInt("kavi.ui.quarterTurns", rotationSurface?.quarterTurns ?: restoredQuarterTurns)
        super.onSaveInstanceState(outState)
    }

    /** Launcher re-entry belongs to the existing reader, not another native loop. */
    override fun onNewIntent(intent: android.content.Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
    }

    override fun onResume() {
        super.onResume()
        readerResumed = true
        rotationSurface?.setActive(window.decorView.hasWindowFocus())
    }

    override fun onPause() {
        readerResumed = false
        rotationSurface?.setActive(false)
        super.onPause()
    }

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        rotationSurface?.setActive(readerResumed && hasFocus)
    }

    override fun onDestroy() {
        deletionWebView?.removeJavascriptInterface("KaviFonts")
        rotationSurface?.close()
        rotationSurface = null
        deletionBack.isEnabled = false
        deletionWebView = null
        super.onDestroy()
    }
}
