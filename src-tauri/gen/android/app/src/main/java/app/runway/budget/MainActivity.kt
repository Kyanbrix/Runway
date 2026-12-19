package app.runway.budget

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

/** Back closes an open dialog first, then returns to Overview, then leaves the app. */
private const val BACK_JS = """
(function () {
  var close = document.querySelector('.dialog .dialog-head .icon-btn');
  if (close) { close.click(); return true; }
  var nav = document.querySelectorAll('.nav-item');
  if (nav.length && nav[0].getAttribute('aria-current') !== 'page') { nav[0].click(); return true; }
  return false;
})()
"""

class MainActivity : TauriActivity() {
  override val handleBackNavigation: Boolean = false

  override fun onCreate(savedInstanceState: Bundle?) {
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)
  }

  override fun onWebViewCreate(webView: WebView) {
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
