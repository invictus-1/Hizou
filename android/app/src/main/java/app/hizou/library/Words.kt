package app.hizou.library

import android.content.Context
import android.content.res.Configuration
import java.io.File
import java.util.Locale

/**
 * What Android shows for Hizou, in the language chosen in Hizou's settings (src-tauri/src/words.rs writes it down), or else
 * the phone's own. The texts are in res/values-…, the same as in src/lang; tests/words.mjs compares them.
 */
fun Context.said(text: Int): String {
    val chosen = runCatching { File(dataDir, "library/language.txt").readText().trim() }.getOrNull()?.takeIf { it.length == 2 } ?: return getString(text)
    return createConfigurationContext(Configuration(resources.configuration).apply { setLocale(Locale(chosen)) }).getString(text)
}
