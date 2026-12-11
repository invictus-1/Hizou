package app.hizou.library

import android.content.Context
import android.graphics.Bitmap
import android.graphics.ColorSpace
import android.graphics.ImageDecoder
import android.view.Surface
import java.io.ByteArrayOutputStream
import java.nio.ByteBuffer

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

    /**
     * Any picture Android can open as a JPEG, the right way up and no longer than [longest], with its
     * real width and height in front (8 bytes). Nothing of it touches the storage. Null if it can't.
     */
    @JvmStatic
    fun picture(bytes: ByteArray, longest: Int): ByteArray? = try {
        var w = 0
        var h = 0
        val made = ImageDecoder.decodeBitmap(ImageDecoder.createSource(ByteBuffer.wrap(bytes))) { d, info, _ ->
            w = info.size.width
            h = info.size.height
            d.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
            d.setTargetColorSpace(ColorSpace.get(ColorSpace.Named.SRGB))
            val most = maxOf(w, h)
            if (most > longest) d.setTargetSize(maxOf(1, (w.toLong() * longest / most).toInt()), maxOf(1, (h.toLong() * longest / most).toInt()))
        }
        val out = ByteArrayOutputStream(bytes.size)
        out.write(ByteBuffer.allocate(8).putInt(w).putInt(h).array())
        val fine = made.compress(Bitmap.CompressFormat.JPEG, 92, out)
        made.recycle()
        if (fine) out.toByteArray() else null
    } catch (_: Throwable) { // also one that's too big for the memory there is
        null
    }
}
