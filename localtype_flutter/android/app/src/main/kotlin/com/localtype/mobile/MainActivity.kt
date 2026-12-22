package com.localtype.mobile

import android.Manifest
import android.app.Activity
import android.content.Intent
import android.content.pm.PackageManager
import android.media.projection.MediaProjectionManager
import android.os.Build
import android.os.Handler
import android.os.Looper
import io.flutter.embedding.android.FlutterActivity
import io.flutter.embedding.engine.FlutterEngine
import io.flutter.plugin.common.MethodChannel
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicInteger

class MainActivity : FlutterActivity() {
    private val voiceChannelName = "localtype/voice"
    private val audioChannelName = "localtype/audio"
    private val cameraChannelName = "localtype/camera"
    private val screenChannelName = "localtype/screen"

    /** 音频写入单线程执行器：保证顺序，且不阻塞主线程 */
    private val audioExecutor = Executors.newSingleThreadExecutor()
    private val pendingAudioWrites = AtomicInteger(0)
    private val mainHandler by lazy { Handler(Looper.getMainLooper()) }

    private var cameraStreamer: CameraStreamer? = null
    private var pendingCameraStart: ((Boolean) -> Unit)? = null

    /** 等待系统录屏授权结果的 Flutter 回调 */
    private var pendingScreenStart: MethodChannel.Result? = null

    override fun configureFlutterEngine(flutterEngine: FlutterEngine) {
        super.configureFlutterEngine(flutterEngine)
        val messenger = flutterEngine.dartExecutor.binaryMessenger

        MethodChannel(messenger, voiceChannelName)
            .setMethodCallHandler { call, result ->
                when (call.method) {
                    "startService" -> {
                        val intent = Intent(this, MicForegroundService::class.java)
                            .apply { action = MicForegroundService.ACTION_START }
                        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                            startForegroundService(intent)
                        } else {
                            startService(intent)
                        }
                        result.success(true)
                    }

                    "stopService" -> {
                        stopService(Intent(this, MicForegroundService::class.java))
                        result.success(true)
                    }

                    "micActive" -> {
                        MicForegroundService.setMicActive(call.arguments == true)
                        result.success(true)
                    }

                    "hasMicPermission" -> {
                        result.success(
                            checkSelfPermission(Manifest.permission.RECORD_AUDIO) ==
                                PackageManager.PERMISSION_GRANTED
                        )
                    }

                    else -> result.notImplemented()
                }
            }

        MethodChannel(messenger, audioChannelName)
            .setMethodCallHandler { call, result ->
                when (call.method) {
                    "start" -> {
                        val rate = call.argument<Int>("rate") ?: 48000
                        val channels = call.argument<Int>("channels") ?: 2
                        audioExecutor.execute {
                            val ok = AudioPlayer.start(rate, channels)
                            mainHandler.post { result.success(ok) }
                        }
                    }

                    "write" -> {
                        val data = call.arguments as? ByteArray
                        // 落后过多（>600ms）时主动丢帧，避免延迟累积
                        if (data == null || data.isEmpty() || pendingAudioWrites.get() > 30) {
                            result.success(null)
                        } else {
                            pendingAudioWrites.incrementAndGet()
                            audioExecutor.execute {
                                AudioPlayer.write(data)
                                pendingAudioWrites.decrementAndGet()
                            }
                            result.success(null)
                        }
                    }

                    "stop" -> {
                        audioExecutor.execute { AudioPlayer.stop() }
                        result.success(null)
                    }

                    else -> result.notImplemented()
                }
            }

        val cameraChannel = MethodChannel(messenger, cameraChannelName)
        val streamer = CameraStreamer(this) { bytes ->
            mainHandler.post { cameraChannel.invokeMethod("frame", bytes) }
        }
        cameraStreamer = streamer
        cameraChannel.setMethodCallHandler { call, result ->
            when (call.method) {
                "start" -> startCamera(
                    call.argument<Boolean>("front") ?: false,
                    call.argument<Int>("width") ?: 640,
                    call.argument<Int>("height") ?: 480,
                    result,
                )

                "stop" -> {
                    streamer.stop()
                    result.success(true)
                }

                else -> result.notImplemented()
            }
        }

        // 手机投屏到电脑：MediaProjection 授权 + 前台服务采集
        val screenChannel = MethodChannel(messenger, screenChannelName)
        screenChannel.setMethodCallHandler { call, result ->
            when (call.method) {
                "start" -> {
                    if (pendingScreenStart != null) {
                        result.error("busy", "正在等待录屏授权", null)
                        return@setMethodCallHandler
                    }
                    ScreenCaptureService.maxWidth = call.argument<Int>("maxWidth") ?: 720
                    ScreenCaptureService.maxHeight = call.argument<Int>("maxHeight") ?: 1280
                    ScreenCaptureService.onFrame = { bytes ->
                        mainHandler.post { screenChannel.invokeMethod("frame", bytes) }
                    }
                    pendingScreenStart = result
                    val manager =
                        getSystemService(MEDIA_PROJECTION_SERVICE) as MediaProjectionManager
                    startActivityForResult(manager.createScreenCaptureIntent(), REQUEST_SCREEN_CAPTURE)
                }

                "stop" -> {
                    stopService(Intent(this, ScreenCaptureService::class.java))
                    result.success(true)
                }

                else -> result.notImplemented()
            }
        }
    }

    private fun hasCameraPermission(): Boolean =
        checkSelfPermission(Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED

    private fun startCamera(
        front: Boolean,
        width: Int,
        height: Int,
        result: MethodChannel.Result,
    ) {
        if (!hasCameraPermission()) {
            pendingCameraStart = { granted ->
                if (granted) {
                    val err = cameraStreamer?.start(front, width, height)
                    if (err == null) result.success(true) else result.error("camera", err, null)
                } else {
                    result.error("permission", "未授予摄像头权限", null)
                }
            }
            requestPermissions(arrayOf(Manifest.permission.CAMERA), REQUEST_CAMERA)
            return
        }
        val err = cameraStreamer?.start(front, width, height)
        if (err == null) result.success(true) else result.error("camera", err, null)
    }

    @Suppress("DEPRECATION")
    override fun onRequestPermissionsResult(
        requestCode: Int,
        permissions: Array<out String>,
        grantResults: IntArray,
    ) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults)
        if (requestCode != REQUEST_CAMERA) return
        val callback = pendingCameraStart
        pendingCameraStart = null
        callback?.invoke(
            grantResults.isNotEmpty() && grantResults[0] == PackageManager.PERMISSION_GRANTED
        )
    }

    @Suppress("DEPRECATION")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        if (requestCode != REQUEST_SCREEN_CAPTURE) return
        val pending = pendingScreenStart ?: return
        pendingScreenStart = null
        if (resultCode != Activity.RESULT_OK || data == null) {
            pending.success(false)
            return
        }
        val intent = Intent(this, ScreenCaptureService::class.java).apply {
            action = ScreenCaptureService.ACTION_START
            putExtra(ScreenCaptureService.EXTRA_RESULT_CODE, resultCode)
            putExtra(ScreenCaptureService.EXTRA_DATA, data)
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            startForegroundService(intent)
        } else {
            startService(intent)
        }
        pending.success(true)
    }

    override fun onDestroy() {
        cameraStreamer?.stop()
        cameraStreamer = null
        stopService(Intent(this, ScreenCaptureService::class.java))
        AudioPlayer.stop()
        audioExecutor.shutdown()
        super.onDestroy()
    }

    companion object {
        private const val REQUEST_CAMERA = 0x4C54
        private const val REQUEST_SCREEN_CAPTURE = 0x4C55
    }
}
