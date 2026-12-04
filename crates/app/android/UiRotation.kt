package app.kavi.reader

import android.app.Activity
import android.view.View
import android.view.ViewGroup
import android.webkit.JavascriptInterface
import android.webkit.WebView

/**
 * One native surface for rotating the entire WebView without rotating Android.
 *
 * Measuring the child with swapped dimensions produces a genuine browser resize.
 * Android's ViewGroup input dispatch applies the inverse child matrix, so browser
 * hit testing, selection, scrolling and reader gestures remain in local axes.
 * Work is bounded to this single child and triggered only by rotation/layout.
 */
class UiRotation(
    private val activity: Activity,
    private val webView: WebView,
    initialQuarterTurns: Int
) : ViewGroup(activity) {
    var quarterTurns: Int = Math.floorMod(initialQuarterTurns, 4)
        private set
    private var closed = false
    private var focusKey = Any()
    @Volatile private var active = false

    companion object {
        // Written on the main thread; never retain an Activity or WebView here.
        @Volatile private var focusedReader: Any? = null

        /** Read the same window-focus gate immediately before a native side effect. */
        internal fun hasFocusedReader(): Boolean = focusedReader != null

        /** Identify one uninterrupted foreground interval without retaining the window. */
        internal fun focusedReaderKey(): Any? = focusedReader
    }

    init {
        addView(webView, LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT))
        webView.addJavascriptInterface(this, "KaviUiRotation")
    }

    /** Only the owning WebView may be substituted at Wry's content-view boundary. */
    fun owns(view: View): Boolean = view === webView

    /** Read the UI-thread lifecycle state from the WebView bridge thread. */
    @JavascriptInterface
    fun isActive(): Boolean = active

    /** Notify after the native window has focus; lock-screen insets are transient. */
    fun setActive(value: Boolean) {
        if (closed || active == value) return
        active = value
        if (value) {
            focusKey = Any()
            focusedReader = focusKey
        } else if (focusedReader === focusKey) {
            focusedReader = null
        }
        webView.evaluateJavascript("window.dispatchEvent(new Event('kavi:window-state'));", null)
    }

    /** Advance clockwise on the UI thread; never request a system orientation. */
    @JavascriptInterface
    fun rotate() {
        activity.runOnUiThread {
            if (!closed) {
                // Cancel an outstanding reader turn even at 180 degrees, where
                // browser dimensions do not change. Existing resize owners dedupe.
                webView.evaluateJavascript("window.dispatchEvent(new Event('resize'));", null)
                quarterTurns = (quarterTurns + 1) % 4
                requestLayout()
            }
        }
    }

    override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
        val width = MeasureSpec.getSize(widthMeasureSpec)
        val height = MeasureSpec.getSize(heightMeasureSpec)
        setMeasuredDimension(width, height)
        val swapped = quarterTurns % 2 != 0
        webView.measure(
            MeasureSpec.makeMeasureSpec(if (swapped) height else width, MeasureSpec.EXACTLY),
            MeasureSpec.makeMeasureSpec(if (swapped) width else height, MeasureSpec.EXACTLY)
        )
    }

    override fun onLayout(changed: Boolean, left: Int, top: Int, right: Int, bottom: Int) {
        val childWidth = webView.measuredWidth
        val childHeight = webView.measuredHeight
        val childLeft = (width - childWidth) / 2
        val childTop = (height - childHeight) / 2
        webView.layout(childLeft, childTop, childLeft + childWidth, childTop + childHeight)
        webView.pivotX = childWidth / 2f
        webView.pivotY = childHeight / 2f
        webView.rotation = quarterTurns * 90f
    }

    /** Release the bridge together with its Activity, including queued requests. */
    fun close() {
        active = false
        if (focusedReader === focusKey) focusedReader = null
        closed = true
        webView.removeJavascriptInterface("KaviUiRotation")
    }
}
