package app.hizou.library

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import android.os.PowerManager

/**
 * Does nothing itself. While it's there, Android lets Hizou go on with what it's doing: making covers,
 * encrypting. It says that Hizou is at work, and nothing about what with.
 */
class Work : Service() {
    private var awake: PowerManager.WakeLock? = null

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        getSystemService(NotificationManager::class.java)
            .createNotificationChannel(NotificationChannel("work", said(R.string.work_channel), NotificationManager.IMPORTANCE_LOW))
        val note = Notification.Builder(this, "work")
            .setSmallIcon(R.mipmap.ic_launcher_foreground)
            .setContentTitle(said(R.string.work))
            .setContentIntent(PendingIntent.getActivity(this, 0, Intent(this, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE))
            .setVisibility(Notification.VISIBILITY_SECRET)
            .setOngoing(true)
            .build()
        if (Build.VERSION.SDK_INT >= 34) startForeground(1, note, ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE) else startForeground(1, note)
        if (awake == null) awake = getSystemService(PowerManager::class.java).newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "hizou:work").apply { acquire() }
        return START_NOT_STICKY
    }

    override fun onDestroy() {
        awake?.release()
        awake = null
        super.onDestroy()
    }
}
