package app.hizou.library

import android.app.Activity
import android.content.Intent
import android.os.Bundle
import android.os.Process

/**
 * Starts Hizou over. Android can make a new window while it's still closing the last one, and then
 * the Rust half ends with the old one and takes the new one along. This runs in a process of its
 * own: it ends what's left of the old one and opens Hizou fresh, behind its gates.
 */
class Again : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val old = intent.getIntExtra("pid", 0)
        if (old > 0) Process.killProcess(old)
        startActivity(Intent(this, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TASK))
        finish()
        Runtime.getRuntime().exit(0)
    }
}
