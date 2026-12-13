package io.github.singularity098.yoink

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import android.os.SystemClock

/**
 * Keeps Yoink running while it downloads and installs. Without it, Android
 * freezes Yoink seconds after the user switches to another app, and the
 * download it was in the middle of breaks off. A foreground service (with
 * its notification, showing the progress) is how Android lets it go on.
 */
class WorkService : Service() {
    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        // Android requires startForeground after startForegroundService, even when told to stop.
        val n = notification(this, text, done, total)
        try {
            if (Build.VERSION.SDK_INT >= 29) {
                startForeground(WORK_ID, n, ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC)
            } else {
                startForeground(WORK_ID, n)
            }
        } catch (e: Exception) {
            // Not allowed now (Yoink was in the background): the work goes on unprotected.
            stopSelf()
            return START_NOT_STICKY
        }
        // Told to stop, or stopped before it got going (but not if new work started since).
        if (!working) finish()
        return START_NOT_STICKY
    }

    /** Android 15's limit on data-sync services (6 hours a day): give up the protection. */
    override fun onTimeout(startId: Int, fgsType: Int) = finish()

    private fun finish() {
        stopForeground(STOP_FOREGROUND_REMOVE)
        stopSelf()
    }

    companion object {
        private const val ACTION_STOP = "io.github.singularity098.yoink.STOP_WORK"
        private const val WORK_CHANNEL = "work"
        private const val CONFIRM_CHANNEL = "confirm"
        private const val WORK_ID = 1
        private const val CONFIRM_ID = 2

        @Volatile private var working = false
        @Volatile private var text = "Starting…"
        @Volatile private var done = 0L
        @Volatile private var total = -1L
        @Volatile private var shownAt = 0L

        /** Starts protecting the work; call it while Yoink is on screen. */
        fun start(context: Context) {
            working = true
            text = "Starting…"
            done = 0
            total = -1
            channels(context)
            runCatching { context.startForegroundService(Intent(context, WorkService::class.java)) }
        }

        fun stop(context: Context) {
            if (!working) return
            working = false
            runCatching {
                context.startService(Intent(context, WorkService::class.java).setAction(ACTION_STOP))
            }
            context.getSystemService(NotificationManager::class.java)?.cancel(WORK_ID)
        }

        /** What the notification says: [total] -1 for no progress bar. Updates are spaced out. */
        fun show(context: Context, what: String, done: Long = 0, total: Long = -1) {
            if (!working) return
            val changed = what != text
            text = what
            this.done = done
            this.total = total
            val now = SystemClock.elapsedRealtime()
            if (!changed && now - shownAt < 700) return
            shownAt = now
            notify(context, WORK_ID, notification(context, what, done, total))
        }

        /** Tells the user an install waits for them to confirm it, when Yoink isn't on screen. */
        fun askToConfirm(context: Context, appName: String?) {
            channels(context)
            val n = builder(context, CONFIRM_CHANNEL)
                .setContentTitle(if (appName != null) "$appName is ready to install" else "An app is ready to install")
                .setContentText("Tap to confirm the install")
                .setSmallIcon(android.R.drawable.stat_sys_download_done)
                .setAutoCancel(true)
                .build()
            notify(context, CONFIRM_ID, n)
        }

        fun clearConfirm(context: Context) {
            context.getSystemService(NotificationManager::class.java)?.cancel(CONFIRM_ID)
        }

        private fun notify(context: Context, id: Int, n: Notification) {
            if (Build.VERSION.SDK_INT >= 33 &&
                context.checkSelfPermission(android.Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
            ) return
            runCatching { context.getSystemService(NotificationManager::class.java)?.notify(id, n) }
        }

        private fun channels(context: Context) {
            val nm = context.getSystemService(NotificationManager::class.java) ?: return
            nm.createNotificationChannel(
                NotificationChannel(WORK_CHANNEL, "Downloads and installs", NotificationManager.IMPORTANCE_LOW).apply {
                    description = "Shown while Yoink downloads and installs apps"
                    setShowBadge(false)
                }
            )
            nm.createNotificationChannel(
                NotificationChannel(CONFIRM_CHANNEL, "Installs to confirm", NotificationManager.IMPORTANCE_DEFAULT).apply {
                    description = "When an install waits for you to confirm it"
                }
            )
        }

        private fun builder(context: Context, channel: String): Notification.Builder {
            val open = PendingIntent.getActivity(
                context, 0,
                Intent(context, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP),
                PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
            )
            return Notification.Builder(context, channel).setContentIntent(open)
        }

        private fun notification(context: Context, what: String, done: Long, total: Long): Notification =
            builder(context, WORK_CHANNEL)
                .setContentTitle("Yoink")
                .setContentText(what)
                .setSmallIcon(android.R.drawable.stat_sys_download)
                .setOngoing(true)
                .setOnlyAlertOnce(true)
                .apply {
                    if (total > 0) setProgress(1000, (done * 1000 / total).toInt().coerceIn(0, 1000), false)
                    else setProgress(0, 0, true)
                    if (Build.VERSION.SDK_INT >= 31) setForegroundServiceBehavior(Notification.FOREGROUND_SERVICE_IMMEDIATE)
                }
                .build()
    }
}
