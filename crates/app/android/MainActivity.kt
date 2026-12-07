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
    private var modalWebView: android.webkit.WebView? = null
    private var readerResumed = false
    private var modalOwner = ""
    private var modalEpoch = 0L
    private val modalBack = object : androidx.activity.OnBackPressedCallback(false) {
        override fun handleOnBackPressed() {
            val expected = org.json.JSONObject.quote(modalOwner)
            val epoch = modalEpoch
            modalWebView?.evaluateJavascript(
                "window.__kaviActiveModal?.cancel($expected,$epoch);",
                null
            )
        }
    }
    override val handleBackNavigation: Boolean
        get() = !modalBack.isEnabled

    /** Back captures the exact selected modal; a late callback cannot cancel its successor. */
    inner class ModalBackBridge(private val source: android.webkit.WebView) {
        @android.webkit.JavascriptInterface
        fun setOwner(owner: String, epoch: Long) {
            if (epoch < 0L || epoch > 9007199254740991L) return
            if (owner.isNotEmpty() && (owner.length > 64 ||
                !owner.matches(Regex("kavi-modal-(deletion|format|update)-[1-9][0-9]{0,19}")))) return
            runOnUiThread {
                if (modalWebView !== source || epoch < modalEpoch ||
                    (epoch == modalEpoch && owner != modalOwner)) return@runOnUiThread
                modalOwner = owner
                modalEpoch = epoch
                modalBack.isEnabled = owner.isNotEmpty()
                val accepted = org.json.JSONObject.quote(owner)
                source.evaluateJavascript("window.__kaviActiveModal?.nativeReady($accepted,$epoch);", null)
            }
        }
    }

    override fun onCreate(savedInstanceState: android.os.Bundle?) {
        restoredQuarterTurns = savedInstanceState?.getInt("kavi.ui.quarterTurns", 0) ?: 0
        delegate.setHandleNativeActionModesEnabled(false)
        super.onCreate(savedInstanceState)
        onBackPressedDispatcher.addCallback(this, modalBack)
    }

    override fun onWebViewCreate(webView: android.webkit.WebView) {
        super.onWebViewCreate(webView)
        rotationSurface?.close()
        rotationSurface = app.kavi.reader.UiRotation(this, webView, restoredQuarterTurns)
        rotationSurface?.setActive(readerResumed && window.decorView.hasWindowFocus())
        modalWebView?.removeJavascriptInterface("KaviModalBack")
        modalOwner = ""
        modalEpoch = 0L
        modalBack.isEnabled = false
        modalWebView = webView
        webView.addJavascriptInterface(ModalBackBridge(webView), "KaviModalBack")
        webView.addJavascriptInterface(app.kavi.reader.FontCatalog(webView.resources, webView.settings.textZoom), "KaviFonts")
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
        modalWebView?.removeJavascriptInterface("KaviFonts")
        rotationSurface?.close()
        rotationSurface = null
        modalBack.isEnabled = false
        modalOwner = ""
        modalEpoch = 0L
        modalWebView?.removeJavascriptInterface("KaviModalBack")
        modalWebView = null
        super.onDestroy()
    }
}
