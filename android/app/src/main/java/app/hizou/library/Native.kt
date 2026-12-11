package app.hizou.library

import android.content.Context
import android.view.Surface

/** The Rust half's doors for what isn't a command (src-tauri/src/phone). */
object Native {
    init {
        // FFmpeg and mpv first, so the engine is found when a video is opened
        for (lib in arrayOf("c++_shared", "avutil", "swresample", "swscale", "avcodec", "avformat", "avfilter", "mpv", "hizou_lib")) {
            System.loadLibrary(lib)
        }
    }

    @JvmStatic external fun init(ctx: Context)
    @JvmStatic external fun attach(surface: Surface)
    @JvmStatic external fun resize(w: Int, h: Int)
    /** Returns once nothing draws on the Surface any more. */
    @JvmStatic external fun detach()
    /** Hizou went out of sight, or is about to be seen again: then the gates may have to shut first. */
    @JvmStatic external fun away(away: Boolean)
    /** Something else needs the sound. */
    @JvmStatic external fun hush()
}
