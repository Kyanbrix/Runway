package app.runway.budget

import android.content.Intent
import android.graphics.Color
import android.os.Bundle
import android.view.ViewGroup
import android.webkit.JavascriptInterface
import android.webkit.WebView
import androidx.activity.OnBackPressedCallback
import androidx.activity.enableEdgeToEdge
import androidx.core.view.ViewCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.updateLayoutParams
import org.json.JSONObject

/** Back closes an open dialog first, then returns to Overview, then leaves the app. */
private const val BACK_JS = """
(function () {
  // The last dialog in the page is the one on top (e.g. a purchase opened
  // from a list in another dialog), so close that one first.
  var closes = document.querySelectorAll('.dialog .dialog-head .icon-btn');
  if (closes.length) { closes[closes.length - 1].click(); return true; }
  var nav = document.querySelectorAll('.nav-item');
  if (nav.length && nav[0].getAttribute('aria-current') !== 'page') { nav[0].click(); return true; }
  return false;
})()
"""

/** Where the browser sends the user back after signing in (see `oauth.rs`). */
private const val AUTH_CALLBACK = "app.runway.budget://auth/callback"

class MainActivity : TauriActivity() {
  override val handleBackNavigation: Boolean = false
  private var webView: WebView? = null
  /** A sign-in link that arrived before the web view existed (cold start). */
  private var pendingAuthUrl: String? = null

  override fun onCreate(savedInstanceState: Bundle?) {
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)
  }

  override fun onNewIntent(intent: Intent) {
    super.onNewIntent(intent)
    setIntent(intent)
    handleAuthIntent(intent)
  }

  /** Hands a sign-in link to the app's JavaScript (`window.runwayAuthCallback`). */
  private fun handleAuthIntent(intent: Intent?) {
    val url = intent?.dataString ?: return
    if (!url.startsWith(AUTH_CALLBACK)) return
    val view = webView
    if (view == null) {
      pendingAuthUrl = url
      return
    }
    deliverAuthUrl(view, url, 0)
  }

  /** Retries for a few seconds in case the app is still starting up. */
  private fun deliverAuthUrl(view: WebView, url: String, attempt: Int) {
    val js = "(function(){ if (window.runwayAuthCallback) { window.runwayAuthCallback(" +
      JSONObject.quote(url) + "); return true; } return false; })()"
    view.post {
      view.evaluateJavascript(js) { delivered ->
        if (delivered != "true" && attempt < 20) {
          view.postDelayed({ deliverAuthUrl(view, url, attempt + 1) }, 500)
        }
      }
    }
  }

  override fun onWebViewCreate(webView: WebView) {
    this.webView = webView
    // Keep the app clear of the status bar, gesture bar, notch and keyboard.
    ViewCompat.setOnApplyWindowInsetsListener(webView) { view, insets ->
      val bars = insets.getInsets(
        WindowInsetsCompat.Type.systemBars() or
          WindowInsetsCompat.Type.displayCutout() or
          WindowInsetsCompat.Type.ime()
      )
      view.updateLayoutParams<ViewGroup.MarginLayoutParams> {
        setMargins(bars.left, bars.top, bars.right, bars.bottom)
      }
      WindowInsetsCompat.CONSUMED
    }
    webView.addJavascriptInterface(AndroidBridge(), "RunwayAndroid")
    (pendingAuthUrl ?: intent?.dataString)?.let { url ->
      pendingAuthUrl = null
      if (url.startsWith(AUTH_CALLBACK)) deliverAuthUrl(webView, url, 0)
    }
    onBackPressedDispatcher.addCallback(this, object : OnBackPressedCallback(true) {
      override fun handleOnBackPressed() {
        webView.evaluateJavascript(BACK_JS) { handled ->
          if (handled != "true") moveTaskToBack(true)
        }
      }
    })
  }

  /** Called from the app's JavaScript as `window.RunwayAndroid`. */
  inner class AndroidBridge {
    /** Paints the status and gesture bar areas to match the app's theme. */
    @JavascriptInterface
    fun setTheme(dark: Boolean) {
      runOnUiThread {
        window.decorView.setBackgroundColor(Color.parseColor(if (dark) "#0e1512" else "#eef2ee"))
        WindowCompat.getInsetsController(window, window.decorView).apply {
          isAppearanceLightStatusBars = !dark
          isAppearanceLightNavigationBars = !dark
        }
      }
    }
  }
}
