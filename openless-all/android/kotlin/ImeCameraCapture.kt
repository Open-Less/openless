package com.openless.app

import android.Manifest
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.ImageFormat
import android.graphics.SurfaceTexture
import android.hardware.camera2.CameraCaptureSession
import android.hardware.camera2.CameraCharacteristics
import android.hardware.camera2.CameraDevice
import android.hardware.camera2.CameraManager
import android.hardware.camera2.CaptureRequest
import android.media.ImageReader
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.util.Log
import android.util.Size
import android.view.Surface
import android.view.TextureView

/**
 * Camera surface used by the OCR overlay. Kept behind an interface so the
 * overlay itself can be exercised without hardware (unit tests inject a fake).
 */
internal interface ImeCameraPreview {
    /** Starts a preview into [view]; [onError] receives a user-readable message. */
    fun start(view: TextureView, onError: (String) -> Unit)

    /** Captures one still frame. Callbacks arrive on the main thread. */
    fun capture(onPicture: (Bitmap) -> Unit, onError: (String) -> Unit)

    fun release()
}

/** Permission helper mirroring the microphone flow: launch an activity when needed. */
internal object ImeCameraPermission {
    fun granted(context: Context): Boolean =
        Build.VERSION.SDK_INT < Build.VERSION_CODES.M ||
            context.checkSelfPermission(Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED

    /** Returns true when already granted; otherwise opens the translucent activity. */
    fun ensure(context: Context): Boolean {
        if (granted(context)) return true
        runCatching {
            context.startActivity(Intent(context, CameraPermissionActivity::class.java).apply {
                addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            })
        }.onFailure { Log.w("ImeCameraPermission", "failed to launch camera permission activity", it) }
        return false
    }
}

/**
 * Minimal Camera2 still-capture pipeline for the in-IME OCR overlay.
 * Every failure path reports a readable message; nothing here throws into the
 * input view, and [release] is idempotent.
 */
internal class ImeCamera2Preview(private val context: Context) : ImeCameraPreview {
    private val handler = Handler(Looper.getMainLooper())
    private var manager: CameraManager? = null
    private var device: CameraDevice? = null
    private var session: CameraCaptureSession? = null
    private var reader: ImageReader? = null
    private var texture: TextureView? = null
    private var pending: ((Bitmap) -> Unit)? = null
    private var failure: ((String) -> Unit)? = null
    private var released = false

    override fun start(view: TextureView, onError: (String) -> Unit) {
        texture = view
        failure = onError
        if (!ImeCameraPermission.granted(context)) {
            onError("需要相机权限才能拍照输入")
            return
        }
        val cameras = context.getSystemService(Context.CAMERA_SERVICE) as? CameraManager
        manager = cameras
        if (cameras == null) {
            onError(noCamera())
            return
        }
        val cameraId = runCatching {
            cameras.cameraIdList.firstOrNull { id ->
                cameras.getCameraCharacteristics(id).get(CameraCharacteristics.LENS_FACING) ==
                    CameraCharacteristics.LENS_FACING_BACK
            } ?: cameras.cameraIdList.firstOrNull()
        }.getOrNull()
        if (cameraId == null) {
            onError(noCamera())
            return
        }
        if (!view.isAvailable) {
            // TextureView reports availability asynchronously; retry once it is ready.
            view.surfaceTextureListener = object : TextureView.SurfaceTextureListener {
                override fun onSurfaceTextureAvailable(surface: SurfaceTexture, width: Int, height: Int) {
                    if (!released) open(cameras, cameraId)
                }
                override fun onSurfaceTextureSizeChanged(surface: SurfaceTexture, width: Int, height: Int) = Unit
                override fun onSurfaceTextureDestroyed(surface: SurfaceTexture): Boolean {
                    // TextureView recycled this surface: drop the stale session so
                    // a later capture cannot target a dead Surface.
                    runCatching { session?.close() }; session = null
                    runCatching { reader?.close() }; reader = null
                    return true
                }
                override fun onSurfaceTextureUpdated(surface: SurfaceTexture) = Unit
            }
            return
        }
        open(cameras, cameraId)
    }

    private fun open(manager: CameraManager, cameraId: String) {
        runCatching {
            manager.openCamera(cameraId, object : CameraDevice.StateCallback() {
                override fun onOpened(camera: CameraDevice) {
                    if (released) { camera.close(); return }
                    device = camera
                    startSession(camera)
                }

                override fun onDisconnected(camera: CameraDevice) {
                    camera.close()
                    device = null
                    fail("相机已被其他应用占用")
                }

                override fun onError(camera: CameraDevice, error: Int) {
                    camera.close()
                    device = null
                    fail("相机启动失败（$error）")
                }
            }, handler)
        }.onFailure { fail("无法打开相机：${it.message ?: it.javaClass.simpleName}") }
    }

    private fun startSession(camera: CameraDevice) {
        val view = texture ?: return
        val surfaceTexture = view.surfaceTexture ?: return
        val jpegSize = runCatching {
            val map = (context.getSystemService(Context.CAMERA_SERVICE) as CameraManager)
                .getCameraCharacteristics(camera.id).get(CameraCharacteristics.SCALER_STREAM_CONFIGURATION_MAP)
            map?.getOutputSizes(ImageFormat.JPEG)?.filter { it.width >= 640 }
                ?.minByOrNull { it.width.toLong() * it.height } ?: Size(1280, 720)
        }.getOrNull() ?: Size(1280, 720)
        val imageReader = ImageReader.newInstance(jpegSize.width, jpegSize.height, ImageFormat.JPEG, 2)
        reader = imageReader
        imageReader.setOnImageAvailableListener({ source ->
            val image = runCatching { source.acquireNextImage() }.getOrNull() ?: return@setOnImageAvailableListener
            val bitmap = runCatching {
                val buffer = image.planes.first().buffer
                val bytes = ByteArray(buffer.remaining()).also { buffer.get(it) }
                BitmapFactory.decodeByteArray(bytes, 0, bytes.size)
            }.getOrNull()
            image.close()
            val callback = pending
            pending = null
            if (bitmap == null) fail("照片解析失败，请重拍") else callback?.invoke(bitmap)
        }, handler)
        surfaceTexture.setDefaultBufferSize(view.width.coerceAtLeast(1), view.height.coerceAtLeast(1))
        val previewSurface = Surface(surfaceTexture)
        runCatching {
            camera.createCaptureSession(listOf(previewSurface, imageReader.surface),
                object : CameraCaptureSession.StateCallback() {
                    override fun onConfigured(ready: CameraCaptureSession) {
                        if (released) return
                        session = ready
                        runCatching {
                            val builder = camera.createCaptureRequest(CameraDevice.TEMPLATE_PREVIEW)
                            builder.addTarget(previewSurface)
                            builder.set(CaptureRequest.CONTROL_MODE, CaptureRequest.CONTROL_MODE_AUTO)
                            ready.setRepeatingRequest(builder.build(), null, handler)
                        }.onFailure { fail("无法开始预览：${it.message ?: "未知错误"}") }
                    }

                    override fun onConfigureFailed(configured: CameraCaptureSession) {
                        fail("相机预览配置失败")
                    }
                }, handler)
        }.onFailure { fail("无法配置相机：${it.message ?: it.javaClass.simpleName}") }
    }

    override fun capture(onPicture: (Bitmap) -> Unit, onError: (String) -> Unit) {
        val ready = session
        val camera = device
        if (ready == null || camera == null) {
            onError("相机尚未就绪，请稍后重试或点重试检测")
            return
        }
        pending = onPicture
        failure = onError
        runCatching {
            val builder = camera.createCaptureRequest(CameraDevice.TEMPLATE_STILL_CAPTURE)
            builder.addTarget(requireNotNull(reader).surface)
            builder.set(CaptureRequest.CONTROL_MODE, CaptureRequest.CONTROL_MODE_AUTO)
            builder.set(CaptureRequest.JPEG_QUALITY, 92.toByte())
            ready.capture(builder.build(), null, handler)
        }.onFailure {
            pending = null
            onError("拍照失败：${it.message ?: it.javaClass.simpleName}")
        }
    }

    override fun release() {
        if (released) return
        released = true
        pending = null
        failure = null
        runCatching { session?.close() }
        runCatching { device?.close() }
        runCatching { reader?.close() }
        session = null
        device = null
        reader = null
        texture?.surfaceTextureListener = null
        texture = null
    }

    private fun fail(message: String) {
        val callback = failure
        failure = null
        callback?.invoke(message)
    }

    private fun noCamera() = "未检测到可用相机"
}
