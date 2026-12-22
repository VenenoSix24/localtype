package com.localtype.mobile

import android.content.Context
import android.graphics.ImageFormat
import android.hardware.camera2.CameraCaptureSession
import android.hardware.camera2.CameraCharacteristics
import android.hardware.camera2.CameraDevice
import android.hardware.camera2.CameraManager
import android.hardware.camera2.CaptureRequest
import android.media.ImageReader
import android.os.Handler
import android.os.HandlerThread
import android.util.Log
import android.util.Size

/**
 * 摄像头推流（M4）：Camera2 + ImageReader(JPEG) 持续出帧，
 * 每帧 JPEG 通过回调交给 Flutter，再由 Flutter 打包成 LTF2/video 帧发给电脑。
 *
 * 说明：用 JPEG 输出格式做重复请求，帧率由 HAL 的 JPEG 编码能力决定（一般 10~30fps），
 * 省掉了 YUV→JPEG 的转换，预览延迟更低。
 */
class CameraStreamer(
    private val context: Context,
    private val onFrame: (ByteArray) -> Unit,
) {
    companion object {
        private const val TAG = "LocalTypeCamera"
    }

    private var thread: HandlerThread? = null
    private var device: CameraDevice? = null
    private var session: CameraCaptureSession? = null
    private var reader: ImageReader? = null

    /** 启动推流；返回错误描述，null 表示已开始（异步打开） */
    fun start(front: Boolean, width: Int, height: Int): String? {
        stop()
        val manager = context.getSystemService(Context.CAMERA_SERVICE) as? CameraManager
            ?: return "无法访问摄像头服务"

        val cameraId = try {
            manager.cameraIdList.firstOrNull { id ->
                val facing = manager.getCameraCharacteristics(id)
                    .get(CameraCharacteristics.LENS_FACING)
                facing == if (front) {
                    CameraCharacteristics.LENS_FACING_FRONT
                } else {
                    CameraCharacteristics.LENS_FACING_BACK
                }
            } ?: manager.cameraIdList.firstOrNull()
        } catch (e: Exception) {
            return "枚举摄像头失败: ${e.message}"
        } ?: return "未找到可用摄像头"

        val size = pickSize(manager, cameraId, width, height)
        val bgThread = HandlerThread("localtype-camera").also { it.start() }
        val handler = Handler(bgThread.looper)
        thread = bgThread

        val imageReader = ImageReader.newInstance(size.width, size.height, ImageFormat.JPEG, 2)
        reader = imageReader
        imageReader.setOnImageAvailableListener({ r ->
            val image = try {
                r.acquireLatestImage()
            } catch (e: Exception) {
                null
            } ?: return@setOnImageAvailableListener
            try {
                val buffer = image.planes[0].buffer
                val bytes = ByteArray(buffer.remaining())
                buffer.get(bytes)
                if (bytes.isNotEmpty()) onFrame(bytes)
            } catch (e: Exception) {
                Log.w(TAG, "读取摄像头帧失败", e)
            } finally {
                image.close()
            }
        }, handler)

        return try {
            manager.openCamera(cameraId, object : CameraDevice.StateCallback() {
                override fun onOpened(camera: CameraDevice) {
                    device = camera
                    openSession(camera, imageReader, handler)
                }

                override fun onDisconnected(camera: CameraDevice) {
                    Log.w(TAG, "摄像头已断开")
                    camera.close()
                    device = null
                }

                override fun onError(camera: CameraDevice, error: Int) {
                    Log.e(TAG, "摄像头错误: $error")
                    camera.close()
                    device = null
                }
            }, handler)
            Log.i(TAG, "打开摄像头 $cameraId (${size.width}x${size.height})")
            null
        } catch (e: Exception) {
            stop()
            "打开摄像头失败: ${e.message}"
        }
    }

    private fun openSession(camera: CameraDevice, imageReader: ImageReader, handler: Handler) {
        try {
            val surfaces = listOf(imageReader.surface)
            @Suppress("DEPRECATION")
            camera.createCaptureSession(surfaces, object : CameraCaptureSession.StateCallback() {
                override fun onConfigured(s: CameraCaptureSession) {
                    session = s
                    try {
                        val request = camera.createCaptureRequest(CameraDevice.TEMPLATE_PREVIEW).apply {
                            addTarget(imageReader.surface)
                            set(
                                CaptureRequest.CONTROL_AF_MODE,
                                CaptureRequest.CONTROL_AF_MODE_CONTINUOUS_PICTURE
                            )
                            set(CaptureRequest.CONTROL_AE_MODE, CaptureRequest.CONTROL_AE_MODE_ON)
                        }
                        s.setRepeatingRequest(request.build(), null, handler)
                        Log.i(TAG, "摄像头推流已启动")
                    } catch (e: Exception) {
                        Log.e(TAG, "启动重复请求失败", e)
                    }
                }

                override fun onConfigureFailed(s: CameraCaptureSession) {
                    Log.e(TAG, "创建采集会话失败")
                }
            }, handler)
        } catch (e: Exception) {
            Log.e(TAG, "createCaptureSession 失败", e)
        }
    }

    /** 选一个接近请求尺寸的 JPEG 输出尺寸 */
    private fun pickSize(manager: CameraManager, cameraId: String, width: Int, height: Int): Size {
        return try {
            val map = manager.getCameraCharacteristics(cameraId)
                .get(CameraCharacteristics.SCALER_STREAM_CONFIGURATION_MAP)
            val sizes = map?.getOutputSizes(ImageFormat.JPEG)?.toList().orEmpty()
            sizes.firstOrNull { it.width == width && it.height == height }
                ?: sizes.filter { it.width == it.height * 4 / 3 }
                    .minByOrNull { Math.abs(it.height - height) }
                ?: sizes.minByOrNull { it.width * it.height }
                ?: Size(width, height)
        } catch (e: Exception) {
            Size(width, height)
        }
    }

    fun stop() {
        try {
            session?.close()
        } catch (_: Exception) {
        }
        session = null
        try {
            device?.close()
        } catch (_: Exception) {
        }
        device = null
        try {
            reader?.close()
        } catch (_: Exception) {
        }
        reader = null
        thread?.quitSafely()
        try {
            thread?.join(500)
        } catch (_: Exception) {
        }
        thread = null
    }
}
