package com.localtype.mobile

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.Service
import android.content.Intent
import android.content.pm.ServiceInfo
import android.content.res.Configuration
import android.graphics.Bitmap
import android.graphics.PixelFormat
import android.hardware.display.DisplayManager
import android.hardware.display.VirtualDisplay
import android.media.ImageReader
import android.media.projection.MediaProjection
import android.media.projection.MediaProjectionManager
import android.os.Build
import android.os.Handler
import android.os.HandlerThread
import android.os.IBinder
import android.os.SystemClock
import androidx.core.app.NotificationCompat
import java.io.ByteArrayOutputStream
import kotlin.math.min

/**
 * 手机投屏到电脑（M5-④）。
 *
 * MediaProjection + VirtualDisplay 把屏幕渲染到 ImageReader，取 RGBA 帧压缩成 JPEG，
 * 通过 [onFrame] 回调交给 MainActivity 的 `localtype/screen` 通道，再经 WebSocket
 * 以 LTF2（channel=video, stream_id=2）发往电脑。
 *
 * Android 14 要求：先带 mediaProjection 类型 startForeground，再 getMediaProjection。
 */
class ScreenCaptureService : Service() {

    companion object {
        const val CHANNEL_ID = "localtype_cast"
        const val NOTIFICATION_ID = 4202
        const val ACTION_START = "com.localtype.mobile.CAST_START"
        const val ACTION_STOP = "com.localtype.mobile.CAST_STOP"
        const val EXTRA_RESULT_CODE = "result_code"
        const val EXTRA_DATA = "result_data"

        /** 帧回调（由 MainActivity 注入，转给 Flutter 通道） */
        @Volatile
        var onFrame: ((ByteArray) -> Unit)? = null

        @Volatile
        var maxWidth: Int = 720

        @Volatile
        var maxHeight: Int = 1280
    }

    private var projection: MediaProjection? = null
    private var virtualDisplay: VirtualDisplay? = null
    private var imageReader: ImageReader? = null
    private var captureThread: HandlerThread? = null
    private var lastFrameAt = 0L
    private val frameIntervalMs = 125L // 约 8fps

    private val projectionCallback = object : MediaProjection.Callback() {
        override fun onStop() {
            stopSelf()
        }
    }

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        createChannel()
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (intent?.action == ACTION_STOP) {
            stopSelf()
            return START_NOT_STICKY
        }

        val resultCode = intent?.getIntExtra(EXTRA_RESULT_CODE, 0) ?: 0
        val data: Intent? = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            intent?.getParcelableExtra(EXTRA_DATA, Intent::class.java)
        } else {
            @Suppress("DEPRECATION")
            intent?.getParcelableExtra(EXTRA_DATA)
        }
        if (data == null) {
            stopSelf()
            return START_NOT_STICKY
        }

        startAsForeground()

        if (projection == null) {
            val manager =
                getSystemService(MEDIA_PROJECTION_SERVICE) as MediaProjectionManager
            projection = manager.getMediaProjection(resultCode, data)?.also {
                it.registerCallback(projectionCallback, Handler(mainLooper))
            }
            setupVirtualDisplay()
        }
        return START_NOT_STICKY
    }

    private fun startAsForeground() {
        val notification: Notification = NotificationCompat.Builder(this, CHANNEL_ID)
            .setContentTitle("LocalType 手机投屏")
            .setContentText("正在把手机屏幕投射到电脑")
            .setSmallIcon(android.R.drawable.ic_menu_camera)
            .setOngoing(true)
            .setPriority(NotificationCompat.PRIORITY_LOW)
            .build()

        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            startForeground(
                NOTIFICATION_ID,
                notification,
                ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PROJECTION
            )
        } else {
            startForeground(NOTIFICATION_ID, notification)
        }
    }

    private fun setupVirtualDisplay() {
        val metrics = resources.displayMetrics
        val screenW = metrics.widthPixels.coerceAtLeast(2)
        val screenH = metrics.heightPixels.coerceAtLeast(2)
        val scale = min(
            min(maxWidth.toFloat() / screenW, maxHeight.toFloat() / screenH),
            1f
        )
        val width = ((screenW * scale).toInt() and 1.inv()).coerceAtLeast(2)
        val height = ((screenH * scale).toInt() and 1.inv()).coerceAtLeast(2)

        releaseDisplay()

        val thread = HandlerThread("localtype-screen-cast").also { it.start() }
        captureThread = thread
        val handler = Handler(thread.looper)

        val reader = ImageReader.newInstance(width, height, PixelFormat.RGBA_8888, 2)
        reader.setOnImageAvailableListener({ r -> handleImage(r) }, handler)
        imageReader = reader

        virtualDisplay = projection?.createVirtualDisplay(
            "LocalTypeCast",
            width,
            height,
            metrics.densityDpi,
            DisplayManager.VIRTUAL_DISPLAY_FLAG_AUTO_MIRROR,
            reader.surface,
            null,
            handler
        )
    }

    private fun handleImage(reader: ImageReader) {
        val image = try {
            reader.acquireLatestImage()
        } catch (_: Throwable) {
            null
        } ?: return

        try {
            val now = SystemClock.elapsedRealtime()
            if (now - lastFrameAt < frameIntervalMs) return
            lastFrameAt = now

            val plane = image.planes[0]
            val width = image.width
            val height = image.height
            val pixelStride = plane.pixelStride
            val rowStride = plane.rowStride
            val rowPadding = rowStride - pixelStride * width
            val paddedWidth = width + rowPadding / pixelStride

            var bitmap = Bitmap.createBitmap(
                paddedWidth,
                height,
                Bitmap.Config.ARGB_8888
            )
            bitmap.copyPixelsFromBuffer(plane.buffer)
            if (paddedWidth != width) {
                val cropped = Bitmap.createBitmap(bitmap, 0, 0, width, height)
                bitmap.recycle()
                bitmap = cropped
            }

            val out = ByteArrayOutputStream()
            bitmap.compress(Bitmap.CompressFormat.JPEG, 55, out)
            bitmap.recycle()
            onFrame?.invoke(out.toByteArray())
        } catch (_: Throwable) {
            // 单帧失败直接丢弃，不影响后续
        } finally {
            image.close()
        }
    }

    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)
        // 旋转后需要按新尺寸重建 VirtualDisplay，否则画面会被拉伸
        if (projection != null) {
            setupVirtualDisplay()
        }
    }

    override fun onDestroy() {
        releaseDisplay()
        projection?.unregisterCallback(projectionCallback)
        projection?.stop()
        projection = null
        onFrame = null
        super.onDestroy()
    }

    private fun releaseDisplay() {
        virtualDisplay?.release()
        virtualDisplay = null
        imageReader?.setOnImageAvailableListener(null, null)
        imageReader?.close()
        imageReader = null
        captureThread?.quitSafely()
        captureThread = null
    }

    private fun createChannel() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            val channel = NotificationChannel(
                CHANNEL_ID,
                "手机投屏",
                NotificationManager.IMPORTANCE_LOW
            ).apply {
                description = "把手机屏幕投射到电脑"
                setShowBadge(false)
            }
            getSystemService(NotificationManager::class.java)
                .createNotificationChannel(channel)
        }
    }
}
