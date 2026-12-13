package app.hizou.library

import android.content.Intent
import android.content.pm.ApplicationInfo
import android.graphics.Color
import android.graphics.Rect
import android.os.Bundle
import android.os.Process
import android.view.MotionEvent
import android.view.SurfaceHolder
import android.view.SurfaceView
import android.view.View
import android.view.ViewGroup
import android.view.WindowManager
import android.webkit.WebView
import androidx.activity.OnBackPressedCallback
import androidx.core.view.ViewCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat

/**
 * Two layers: the page (the whole interface), and behind it a Surface that the engine draws videos
 * on. The page is see-through where a video should show.
 */
class MainActivity : TauriActivity(), SurfaceHolder.Callback {
    private var page: WebView? = null
    private var stage: SurfaceView? = null
    private var insets = "0,0,0,0,0"
    lateinit var media: Media
        private set

    private companion object {
        /** The Rust half belongs to the first window this process makes, and ends with it (see Again). */
        var made = false
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        Native.init(applicationContext)
        WindowCompat.setDecorFitsSystemWindows(window, false)
        // What's in here is nobody else's business: not in screenshots, not in the list of recent apps.
        if (applicationInfo.flags and ApplicationInfo.FLAG_DEBUGGABLE == 0) {
            window.setFlags(WindowManager.LayoutParams.FLAG_SECURE, WindowManager.LayoutParams.FLAG_SECURE)
        }
        media = Media(this)
        if (made) {
            startActivity(Intent(this, Again::class.java).putExtra("pid", Process.myPid()).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
            return super.onCreate(savedInstanceState)
        }
        made = true
        super.onCreate(savedInstanceState)
        onBackPressedDispatcher.addCallback(this, object : OnBackPressedCallback(true) {
            // The page closes what's open, or says there's nothing left to close.
            override fun handleOnBackPressed() {
                val p = page ?: return leave()
                p.evaluateJavascript("!!(window.hizouBack && window.hizouBack())") { if (it != "true") leave() }
            }
        })
    }

    fun leave() {
        moveTaskToBack(true)
    }

    override fun onWebViewCreate(webView: WebView) {
        page = webView
        webView.settings.apply {
            setGeolocationEnabled(false)
            javaScriptCanOpenWindowsAutomatically = false
            allowFileAccess = false
            allowContentAccess = false
            setSupportZoom(false)
            // The phone's bigger text, up to where things stop fitting
            textZoom = textZoom.coerceIn(85, 120)
        }
        webView.isVerticalScrollBarEnabled = false
        webView.isHorizontalScrollBarEnabled = false
        webView.overScrollMode = View.OVER_SCROLL_NEVER
        webView.importantForAutofill = View.IMPORTANT_FOR_AUTOFILL_NO_EXCLUDE_DESCENDANTS
        ViewCompat.setOnApplyWindowInsetsListener(webView) { _, all ->
            val d = resources.displayMetrics.density
            val bars = all.getInsets(WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout())
            val keys = all.getInsets(WindowInsetsCompat.Type.ime())
            insets = listOf(bars.top, bars.right, bars.bottom, bars.left, keys.bottom).joinToString(",") { (it / d).toString() }
            tellInsets()
            lively()
            WindowInsetsCompat.CONSUMED
        }
        // Once it's in the window
        webView.post {
            val s = SurfaceView(this)
            s.visibility = View.GONE
            s.holder.addCallback(this)
            (webView.parent as ViewGroup).addView(s, 0, ViewGroup.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT))
            stage = s
            webView.setBackgroundColor(Color.TRANSPARENT)
            ViewCompat.requestApplyInsets(webView)
        }
    }

    /** How much of each edge the phone's own bars take. The page also asks for it when it loads. */
    fun tellInsets() {
        page?.evaluateJavascript("window.hizouInsets && window.hizouInsets($insets)", null)
    }

    /** The top and the height of each place, as the page measures. None: the sides are Android's again. */
    fun keepEdges(at: LongArray) {
        val p = page ?: return
        val d = resources.displayMetrics.density
        ViewCompat.setSystemGestureExclusionRects(p, at.toList().chunked(2).filter { it.size == 2 }.map { (top, height) -> Rect(0, (top * d).toInt(), p.width, ((top + height) * d).toInt()) })
    }

    fun showStage(on: Boolean) {
        stage?.visibility = if (on) View.VISIBLE else View.GONE
        lively()
    }

    /**
     * As smooth as the screen goes while it's being touched, and 60 times a second after that:
     * a lantern that sways doesn't need more, and it's half the work. Videos choose for themselves.
     */
    private fun lively() {
        rate(0f)
        page?.removeCallbacks(calm)
        if (stage?.visibility != View.VISIBLE) page?.postDelayed(calm, 4000)
    }

    private val calm = Runnable { rate(60f) }

    private fun rate(hz: Float) {
        if (window.attributes.preferredRefreshRate != hz) window.attributes = window.attributes.apply { preferredRefreshRate = hz }
    }

    override fun dispatchTouchEvent(e: MotionEvent): Boolean {
        lively()
        return super.dispatchTouchEvent(e)
    }

    override fun surfaceCreated(holder: SurfaceHolder) = Native.attach(holder.surface)
    override fun surfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int) = Native.resize(width, height)
    override fun surfaceDestroyed(holder: SurfaceHolder) = Native.detach()

    override fun onStart() {
        // Before anything is drawn: the gates may have to be shut.
        Native.away(false)
        super.onStart()
        media.foreground(true)
    }

    override fun onStop() {
        Native.away(true)
        media.foreground(false)
        super.onStop()
    }

    override fun onDestroy() {
        media.release()
        super.onDestroy()
    }
}
