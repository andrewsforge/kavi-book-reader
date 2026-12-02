package app.kavi.reader

import android.app.Activity
import android.webkit.WebView

/**
 * Presentation readiness for fixed-layout (PDF) rendering (P-018 T-018).
 *
 * The WebView's synchronous compositor can drop its BeginFrame loop after a touch
 * gesture ends; a canvas inserted by a later asynchronous render then sits in the
 * DOM without being composited. `WebView.postVisualStateCallback` is the platform
 * primitive for this case: it schedules a frame for the current DOM state and
 * invokes the callback once that frame is ready to draw. The reply is delivered
 * back into the page by evaluating `window.__kaviPdfVisualState.settle(token)`.
 *
 * Both calls must run on the UI thread; the JNI call from Rust arrives on the
 * Wry main pipe, so the work is posted with `runOnUiThread`.
 */
object VisualState {
    @JvmStatic
    fun request(activity: Activity, webView: WebView, token: Long) {
        activity.runOnUiThread {
            webView.postVisualStateCallback(token, object : WebView.VisualStateCallback() {
                override fun onComplete(requestId: Long) {
                    webView.evaluateJavascript(
                        "window.__kaviPdfVisualState && window.__kaviPdfVisualState.settle($requestId);",
                        null
                    )
                }
            })
        }
    }
}
