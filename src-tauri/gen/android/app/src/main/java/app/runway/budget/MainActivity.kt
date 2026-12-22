package app.runway.budget

import android.content.Intent
import android.graphics.Color
import android.net.Uri
import android.os.Bundle
import android.util.Base64
import android.view.ViewGroup
import android.webkit.JavascriptInterface
import android.webkit.WebView
import androidx.activity.OnBackPressedCallback
import androidx.activity.enableEdgeToEdge
import androidx.core.content.IntentCompat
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

/** Pictures larger than this aren't screenshots. */
private const val MAX_SHARED_BYTES = 20 * 1024 * 1024
/** Matches `MAX_PICTURES` in the import dialog. */
private const val MAX_SHARED = 30

class MainActivity : TauriActivity() {
  override val handleBackNavigation: Boolean = false
  private var webView: WebView? = null
  /** A sign-in link that arrived before the web view existed (cold start). */
  private var pendingAuthUrl: String? = null
  /** Screenshots shared to Runway, until the app's JavaScript collects them. */
  @Volatile private var sharedImages: List<Uri> = emptyList()

  override fun onCreate(savedInstanceState: Bundle?) {
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)
  }

  override fun onNewIntent(intent: Intent) {
    super.onNewIntent(intent)
    setIntent(intent)
    handleAuthIntent(intent)
    if (takeSharedImages(intent)) webView?.let { deliverSharedImages(it) }
  }

  /** Remembers pictures another app shared (see the manifest's SEND filter). */
  private fun takeSharedImages(intent: Intent?): Boolean {
    val uris = when (intent?.action) {
      Intent.ACTION_SEND ->
        listOfNotNull(IntentCompat.getParcelableExtra(intent, Intent.EXTRA_STREAM, Uri::class.java))
      Intent.ACTION_SEND_MULTIPLE ->
        IntentCompat.getParcelableArrayListExtra(intent, Intent.EXTRA_STREAM, Uri::class.java).orEmpty()
      else -> emptyList()
    }
    // Only pictures handed over by another app, never a path into our own files.
    sharedImages = uris.filter { it.scheme == "content" && it.authority?.startsWith(packageName) != true }.take(MAX_SHARED)
    return sharedImages.isNotEmpty()
  }

  private fun deliverSharedImages(view: WebView) {
    // Not again when the activity is recreated.
    setIntent(Intent(this, MainActivity::class.java))
    deliver(view, "runwaySharedImages", sharedImages.size.toString(), 0)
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
    deliverAuthUrl(view, url)
  }

  private fun deliverAuthUrl(view: WebView, url: String) =
    deliver(view, "runwayAuthCallback", JSONObject.quote(url), 0)

  /**
   * Calls `window.<function>(<argument>)`. Retries for a few seconds in case
   * the app is still starting up.
   */
  private fun deliver(view: WebView, function: String, argument: String, attempt: Int) {
    val js = "(function(){ if (window.$function) { window.$function($argument); return true; } return false; })()"
    view.post {
      view.evaluateJavascript(js) { delivered ->
        if (delivered != "true" && attempt < 20) {
          view.postDelayed({ deliver(view, function, argument, attempt + 1) }, 500)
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
      if (url.startsWith(AUTH_CALLBACK)) deliverAuthUrl(webView, url)
    }
    if (takeSharedImages(intent)) deliverSharedImages(webView)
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
    /** A shared picture as base64, or "" if it can't be read. */
    @JavascriptInterface
    fun sharedImage(index: Int): String {
      val uri = sharedImages.getOrNull(index) ?: return ""
      return try {
        val bytes = contentResolver.openInputStream(uri)?.use { input ->
          val out = java.io.ByteArrayOutputStream()
          val buffer = ByteArray(64 * 1024)
          while (true) {
            val n = input.read(buffer)
            if (n < 0) break
            out.write(buffer, 0, n)
            if (out.size() > MAX_SHARED_BYTES) return ""
          }
          out.toByteArray()
        }
        if (bytes == null) "" else Base64.encodeToString(bytes, Base64.NO_WRAP)
      } catch (e: Exception) {
        ""
      }
    }

    @JavascriptInterface
    fun clearSharedImages() {
      sharedImages = emptyList()
    }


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
