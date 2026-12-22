package com.localtype.mobile

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.Service
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import android.os.PowerManager
import androidx.core.app.NotificationCompat

/**
 * 语音待命前台服务。
 *
 * 作用：让 App 退到后台时仍保持进程存活，并声明 microphone 类型前台服务，
 * 满足 Android 11+ 后台录音的限制。实际录音由 Flutter 端 record 插件完成。
 */
class MicForegroundService : Service() {

    private var wakeLock: PowerManager.WakeLock? = null

    companion object {
        const val CHANNEL_ID = "localtype_voice"
        const val NOTIFICATION_ID = 4201
        const val ACTION_START = "com.localtype.mobile.VOICE_START"
        const val ACTION_STOP = "com.localtype.mobile.VOICE_STOP"

        /** 当前运行中的服务实例（用于更新通知文案） */
        @Volatile
        private var instance: MicForegroundService? = null

        /** 电脑正在调用麦克风时更新通知，让手机端也能看到状态 */
        fun setMicActive(active: Boolean) {
            instance?.updateText(
                if (active) "电脑正在使用手机麦克风…" else "电脑热键会调用手机麦克风"
            )
        }
    }

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        instance = this
        createChannel()
        // 保持 CPU 运行：息屏/待机时也能及时响应电脑的录音指令
        try {
            val pm = getSystemService(POWER_SERVICE) as PowerManager
            wakeLock = pm.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "LocalType:voice").apply {
                setReferenceCounted(false)
                acquire()
            }
        } catch (_: Throwable) {
        }
    }

    override fun onDestroy() {
        instance = null
        try {
            wakeLock?.let { if (it.isHeld) it.release() }
        } catch (_: Throwable) {
        }
        wakeLock = null
        super.onDestroy()
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (intent?.action == ACTION_STOP) {
            stopForeground(true)
            stopSelf()
            return START_NOT_STICKY
        }

        val notification = buildNotification("电脑热键会调用手机麦克风")

        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            try {
                startForeground(
                    NOTIFICATION_ID,
                    notification,
                    ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE
                )
            } catch (e: SecurityException) {
                // 未授予麦克风权限时无法声明 microphone 类型前台服务
                stopSelf()
                return START_NOT_STICKY
            }
        } else {
            startForeground(NOTIFICATION_ID, notification)
        }

        return START_NOT_STICKY
    }

    private fun updateText(text: String) {
        try {
            getSystemService(NotificationManager::class.java)
                .notify(NOTIFICATION_ID, buildNotification(text))
        } catch (_: Throwable) {
        }
    }

    private fun buildNotification(text: String): Notification =
        NotificationCompat.Builder(this, CHANNEL_ID)
            .setContentTitle("LocalType 语音待命")
            .setContentText(text)
            .setSmallIcon(android.R.drawable.ic_btn_speak_now)
            .setOngoing(true)
            .setPriority(NotificationCompat.PRIORITY_LOW)
            .build()

    private fun createChannel() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            val channel = NotificationChannel(
                CHANNEL_ID,
                "语音输入",
                NotificationManager.IMPORTANCE_LOW
            ).apply {
                description = "保持手机麦克风待命"
                setShowBadge(false)
            }
            getSystemService(NotificationManager::class.java)
                .createNotificationChannel(channel)
        }
    }
}
