package app.hizou.library

import android.app.Activity
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.media.AudioAttributes
import android.media.AudioFocusRequest
import android.media.AudioManager
import android.os.Build
import android.os.Handler
import android.os.Looper

/**
 * Hizou among the phone's other sound, as Dōga does it: it pauses for a call, for another app that
 * starts playing, and when headphones are unplugged. There's no media notification on purpose: it
 * would show on the lock screen that something is playing.
 */
class Media(private val activity: Activity) {
    private val audio = activity.getSystemService(AudioManager::class.java)
    private val main = Handler(Looper.getMainLooper())
    private var playing = false
    private var listening = false

    private val focus = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN)
        .setAudioAttributes(AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_MEDIA).setContentType(AudioAttributes.CONTENT_TYPE_MOVIE).build())
        .setOnAudioFocusChangeListener({ change ->
            if (change == AudioManager.AUDIOFOCUS_LOSS || change == AudioManager.AUDIOFOCUS_LOSS_TRANSIENT) Native.hush()
        }, main)
        .build()

    // headphones unplugged (or Bluetooth gone): the sound would come out of the speaker
    private val noisy = object : BroadcastReceiver() {
        override fun onReceive(ctx: Context, intent: Intent) {
            if (intent.action == AudioManager.ACTION_AUDIO_BECOMING_NOISY) Native.hush()
        }
    }

    fun playing(on: Boolean) {
        if (on == playing) return
        playing = on
        if (!on) {
            audio.abandonAudioFocusRequest(focus)
            return deaf()
        }
        if (audio.requestAudioFocus(focus) != AudioManager.AUDIOFOCUS_REQUEST_GRANTED) Native.hush() // a call is on
        if (!listening) {
            val what = IntentFilter(AudioManager.ACTION_AUDIO_BECOMING_NOISY)
            if (Build.VERSION.SDK_INT >= 33) activity.registerReceiver(noisy, what, Context.RECEIVER_NOT_EXPORTED)
            else activity.registerReceiver(noisy, what)
            listening = true
        }
    }

    fun foreground(on: Boolean) {
        if (!on) playing(false)
    }

    private fun deaf() {
        if (listening) runCatching { activity.unregisterReceiver(noisy) }
        listening = false
    }

    fun release() = playing(false)
}
