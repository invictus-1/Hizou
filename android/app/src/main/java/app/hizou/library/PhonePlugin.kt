package app.hizou.library

import android.Manifest
import android.app.Activity
import android.content.ContentValues
import android.content.Intent
import android.content.pm.ActivityInfo
import android.content.pm.PackageManager
import android.media.MediaScannerConnection
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Environment
import android.os.storage.StorageManager
import android.provider.MediaStore
import android.provider.Settings
import android.view.WindowManager
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSArray
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import java.io.File
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

@InvokeArg
class OnOff { var on: Boolean = false }

@InvokeArg
class Shade { var on: Boolean = true; var chosen: Boolean = false }

@InvokeArg
class Turn { var way: String = "free" }

@InvokeArg
class Bars { var light: Boolean = false; var hidden: Boolean = false }

@InvokeArg
class Words { var text: String = "" }

@InvokeArg
class Edges { var at: LongArray = longArrayOf() }

@InvokeArg
class Paths { var paths: Array<String> = arrayOf(); var sizes: LongArray = longArrayOf(); var times: LongArray = longArrayOf() }

/** What only Android can do, asked for by the Rust half (phone/mod.rs). */
@TauriPlugin
class PhonePlugin(private val activity: Activity) : Plugin(activity) {
    private val main get() = activity as MainActivity

    private fun mayRead() =
        if (Build.VERSION.SDK_INT >= 30) Environment.isExternalStorageManager()
        else activity.checkSelfPermission(Manifest.permission.WRITE_EXTERNAL_STORAGE) == PackageManager.PERMISSION_GRANTED

    /** May Hizou read folders, and which storage is there? */
    @Command
    fun access(invoke: Invoke) {
        val places = JSArray()
        fun add(dir: File?, name: String) {
            val path = dir?.let { runCatching { it.canonicalPath }.getOrNull() } ?: return
            places.put(JSObject().put("path", path).put("name", name))
        }
        if (Build.VERSION.SDK_INT >= 30) {
            for (v in activity.getSystemService(StorageManager::class.java).storageVolumes) {
                if (v.state == Environment.MEDIA_MOUNTED || v.state == Environment.MEDIA_MOUNTED_READ_ONLY) {
                    add(v.directory, if (v.isPrimary) activity.said(R.string.this_phone) else v.getDescription(activity))
                }
            }
        } else {
            // each volume's app folder is <volume>/Android/data/…
            activity.getExternalFilesDirs(null).filterNotNull().forEachIndexed { i, d ->
                add(File(d.path.substringBefore("/Android/data/")), activity.said(if (i == 0) R.string.this_phone else R.string.sd_card))
            }
        }
        main.runOnUiThread { main.tellInsets() }
        invoke.resolve(JSObject().put("on", mayRead()).put("places", places).put("bin", Build.VERSION.SDK_INT >= 30))
    }

    @Command
    fun allow(invoke: Invoke) {
        main.runOnUiThread {
            if (Build.VERSION.SDK_INT < 30) {
                @Suppress("DEPRECATION")
                activity.requestPermissions(arrayOf(Manifest.permission.READ_EXTERNAL_STORAGE, Manifest.permission.WRITE_EXTERNAL_STORAGE), 1)
            } else {
                try {
                    activity.startActivity(Intent(Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION, Uri.parse("package:${activity.packageName}")))
                } catch (_: Exception) {
                    activity.startActivity(Intent(Settings.ACTION_MANAGE_ALL_FILES_ACCESS_PERMISSION))
                }
            }
            invoke.resolve()
        }
    }

    @Command
    fun stage(invoke: Invoke) {
        val on = invoke.parseArgs(OnOff::class.java).on
        main.runOnUiThread { main.showStage(on); invoke.resolve() }
    }

    /** The screen stays on while a video plays, and other sound makes room. */
    @Command
    fun playing(invoke: Invoke) {
        val on = invoke.parseArgs(OnOff::class.java).on
        main.runOnUiThread {
            val flag = WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON
            if (on) activity.window.addFlags(flag) else activity.window.clearFlags(flag)
            main.media.playing(on)
            invoke.resolve()
        }
    }

    /** Out of screenshots and recordings, or not (phone/shade.rs). */
    @Command
    fun shade(invoke: Invoke) {
        val args = invoke.parseArgs(Shade::class.java)
        main.runOnUiThread { main.shade(args.on, args.chosen); invoke.resolve() }
    }

    @Command
    fun turn(invoke: Invoke) {
        val way = invoke.parseArgs(Turn::class.java).way
        main.runOnUiThread {
            activity.requestedOrientation = when (way) {
                "wide" -> ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
                "tall" -> ActivityInfo.SCREEN_ORIENTATION_SENSOR_PORTRAIT
                else -> ActivityInfo.SCREEN_ORIENTATION_USER
            }
            invoke.resolve()
        }
    }

    @Command
    fun bars(invoke: Invoke) {
        val args = invoke.parseArgs(Bars::class.java)
        main.runOnUiThread {
            WindowCompat.getInsetsController(activity.window, activity.window.decorView).apply {
                isAppearanceLightStatusBars = args.light
                isAppearanceLightNavigationBars = args.light
                systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
                if (args.hidden) hide(WindowInsetsCompat.Type.systemBars()) else show(WindowInsetsCompat.Type.systemBars())
            }
            invoke.resolve()
        }
    }

    /** Where the page wants the sides of the screen for itself, instead of "go back". */
    @Command
    fun edges(invoke: Invoke) {
        val at = invoke.parseArgs(Edges::class.java).at
        main.runOnUiThread {
            main.keepEdges(at)
            invoke.resolve()
        }
    }

    /** While something long is being done, so Android lets it go on with the screen off. */
    @Command
    fun hold(invoke: Invoke) {
        val on = invoke.parseArgs(OnOff::class.java).on
        main.runOnUiThread {
            val work = Intent(activity, Work::class.java)
            try {
                if (on) activity.startForegroundService(work) else activity.stopService(work)
                invoke.resolve()
            } catch (e: Exception) { // not from the background, if Hizou is there already
                invoke.reject(e.message ?: "no")
            }
        }
    }

    /**
     * Puts photos and videos in Android's bin, which keeps them for 30 days, and says which ones are
     * in there. What can't be put there stays where it is.
     */
    @Command
    fun bin(invoke: Invoke) {
        val all = invoke.parseArgs(Paths::class.java)
        Thread {
            val kept = JSArray()
            if (Build.VERSION.SDK_INT >= 30) {
                // (Hizou had Android look at them first. A file that was only just written counts as
                // unfinished until then: it would be hidden for a week and not called deleted.)
                all.paths.forEachIndexed { i, p ->
                    val f = File(p)
                    if (f.length() == all.sizes[i] && f.lastModified() == all.times[i] && trash(p)) kept.put(p)
                }
            }
            invoke.resolve(JSObject().put("kept", kept))
        }.start()
    }

    @androidx.annotation.RequiresApi(30)
    private fun trash(path: String): Boolean = try {
        val all = MediaStore.Files.getContentUri(MediaStore.VOLUME_EXTERNAL)
        val about = arrayOf(MediaStore.MediaColumns._ID, MediaStore.MediaColumns.VOLUME_NAME, MediaStore.MediaColumns.IS_PENDING)
        val file = activity.contentResolver.query(all, about, "${MediaStore.MediaColumns.DATA}=?", arrayOf(path), null)
            ?.use { if (it.moveToFirst() && it.getInt(2) == 0) MediaStore.Files.getContentUri(it.getString(1), it.getLong(0)) else null }
        val now = ContentValues().apply { put(MediaStore.MediaColumns.IS_TRASHED, 1) }
        file != null && activity.contentResolver.update(file, now, null, null) == 1 && activity.contentResolver.query(
            file, arrayOf(MediaStore.MediaColumns.IS_TRASHED),
            Bundle().apply { putInt(MediaStore.QUERY_ARG_MATCH_TRASHED, MediaStore.MATCH_INCLUDE) }, null
        )?.use { it.moveToFirst() && it.getInt(0) == 1 } == true
    } catch (_: Exception) {
        false
    }

    /** Takes files out of Android's bin again, and says which ones are out. */
    @Command
    fun unbin(invoke: Invoke) {
        val paths = invoke.parseArgs(Paths::class.java).paths
        Thread {
            val out = JSArray()
            val at = JSArray() // where each is now
            if (Build.VERSION.SDK_INT >= 30) paths.forEach { p -> untrash(p)?.let { out.put(p); at.put(it) } }
            invoke.resolve(JSObject().put("out", out).put("at", at))
        }.start()
    }

    /** Android gives it its name back, or one like "sea (1).jpg" if that's taken by now. Says where it is. */
    @androidx.annotation.RequiresApi(30)
    private fun untrash(path: String): String? = try {
        val all = MediaStore.Files.getContentUri(MediaStore.VOLUME_EXTERNAL)
        fun too() = Bundle().apply { putInt(MediaStore.QUERY_ARG_MATCH_TRASHED, MediaStore.MATCH_INCLUDE) }
        val which = too().apply {
            putString(android.content.ContentResolver.QUERY_ARG_SQL_SELECTION, "${MediaStore.MediaColumns.DATA}=?")
            putStringArray(android.content.ContentResolver.QUERY_ARG_SQL_SELECTION_ARGS, arrayOf(path))
        }
        val file = activity.contentResolver.query(all, arrayOf(MediaStore.MediaColumns._ID, MediaStore.MediaColumns.VOLUME_NAME), which, null)
            ?.use { if (it.moveToFirst()) MediaStore.Files.getContentUri(it.getString(1), it.getLong(0)) else null }
        val now = ContentValues().apply { put(MediaStore.MediaColumns.IS_TRASHED, 0) }
        // Only if the file is where Android says it is now, and it won't be deleted later after all.
        if (file == null || activity.contentResolver.update(file, now, too()) != 1 || File(path).exists()) null else activity.contentResolver.query(
            file, arrayOf(MediaStore.MediaColumns.DATA, MediaStore.MediaColumns.IS_TRASHED, MediaStore.MediaColumns.DATE_EXPIRES), too(), null
        )?.use { if (it.moveToFirst() && it.getInt(1) == 0 && it.isNull(2) && File(it.getString(0)).isFile) it.getString(0) else null }
    } catch (_: Exception) {
        null
    }

    /** Files Hizou wrote: from here on Android's gallery shows them too. */
    @Command
    fun seen(invoke: Invoke) {
        val paths = invoke.parseArgs(Paths::class.java).paths
        Thread { learn(paths); invoke.resolve() }.start()
    }

    /** Has Android look at files, and waits for it. */
    private fun learn(paths: Array<String>) {
        if (paths.isEmpty()) return
        val left = CountDownLatch(paths.size)
        MediaScannerConnection.scanFile(activity, paths, null) { _, _ -> left.countDown() }
        left.await(10L + paths.size, TimeUnit.SECONDS)
    }

    @Command
    fun fingerCan(invoke: Invoke) { invoke.resolve(JSObject().put("can", Finger.can(activity))) }

    @Command
    fun fingerDrop(invoke: Invoke) { Finger.drop(); invoke.resolve() }

    @Command
    fun fingerKeep(invoke: Invoke) {
        val text = invoke.parseArgs(Words::class.java).text
        main.runOnUiThread { Finger.keep(activity, text) { got, why -> invoke.resolve(JSObject().put("secret", got).put("why", why)) } }
    }

    @Command
    fun fingerOpen(invoke: Invoke) {
        val text = invoke.parseArgs(Words::class.java).text
        main.runOnUiThread { Finger.open(activity, text) { got, why -> invoke.resolve(JSObject().put("secret", got).put("why", why)) } }
    }

    @Command
    fun leave(invoke: Invoke) {
        main.runOnUiThread { main.leave(); invoke.resolve() }
    }
}
