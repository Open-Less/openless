package com.openless.app

import android.Manifest
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Bitmap
import android.graphics.Color
import android.graphics.drawable.GradientDrawable
import android.os.Bundle
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.TextView
import android.widget.Toast
import androidx.activity.ComponentActivity
import androidx.camera.core.CameraSelector
import androidx.camera.core.ImageCapture
import androidx.camera.core.ImageCaptureException
import androidx.camera.core.Preview
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.camera.view.PreviewView
import androidx.core.content.ContextCompat
import java.io.File

/**
 * Foreground photo capture for "拍照输入".
 *
 * The IME service must not request permissions or hold a camera lifecycle,
 * so the overlay launches this activity (NEW_TASK) and the activity:
 * 1. requests CAMERA permission itself, then continues into the preview;
 * 2. shows a live CameraX preview in a rounded card with a shutter button;
 * 3. falls back to the system camera app if CameraX cannot start;
 * 4. runs OCR (existing engine seam, see [ImeOcrEngineFactory]) and hands the
 *    downscaled bitmap + recognised blocks to the IME overlay through
 *    [ImePhotoCaptureBus] for manual selection and insertion.
 *
 * When the IME panel is no longer alive to receive the result, the
 * recognised text is copied to the clipboard instead of being lost.
 */
class ImeCameraCaptureActivity : ComponentActivity() {

    private var previewView: PreviewView? = null
    private var imageCapture: ImageCapture? = null
    private var cameraProvider: ProcessCameraProvider? = null
    private var shutter: TextView? = null
    private var hint: TextView? = null
    private var usingSystemCamera = false
    private var capturing = false
    private var recognizing = false
    private var finished = false
    private var systemCameraPollAttempts = 0

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        window.statusBarColor = Color.TRANSPARENT
        val root = FrameLayout(this).apply { setBackgroundColor(0xE6000000.toInt()) }
        val card = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            background = GradientDrawable().apply {
                cornerRadius = dp(22).toFloat()
                setColor(Color.WHITE)
            }
            setPadding(dp(16), dp(12), dp(16), dp(12))
        }
        val header = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
        }
        header.addView(TextView(this).apply {
            text = "拍照输入"
            textSize = 17f
            setTextColor(Color.BLACK)
        }, LinearLayout.LayoutParams(0, dp(40), 1f))
        header.addView(TextView(this).apply {
            text = "✕"
            textSize = 16f
            gravity = Gravity.CENTER
            contentDescription = "关闭"
            setTextColor(Color.DKGRAY)
            isFocusable = true
            setOnClickListener { cancel() }
        }, LinearLayout.LayoutParams(dp(40), dp(40)))
        card.addView(header, LinearLayout.LayoutParams(-1, dp(40)))

        hint = TextView(this).apply {
            text = "正在打开相机…"
            textSize = 13f
            setTextColor(Color.DKGRAY)
            gravity = Gravity.CENTER
        }
        card.addView(hint, LinearLayout.LayoutParams(-1, dp(28)))

        val frame = FrameLayout(this).apply {
            background = GradientDrawable().apply { cornerRadius = dp(18).toFloat(); setColor(Color.BLACK) }
            clipToOutline = true
        }
        previewView = PreviewView(this).apply { scaleType = PreviewView.ScaleType.FILL_CENTER }
        frame.addView(previewView, FrameLayout.LayoutParams(-1, -1))
        shutter = TextView(this).apply {
            text = "拍照"
            textSize = 15f
            gravity = Gravity.CENTER
            setTextColor(Color.WHITE)
            background = GradientDrawable().apply { shape = GradientDrawable.OVAL; setColor(Color.parseColor("#2563EB")) }
            isFocusable = true
            contentDescription = "拍照"
            setOnClickListener { takePhoto() }
        }
        frame.addView(shutter, FrameLayout.LayoutParams(dp(72), dp(72),
            Gravity.BOTTOM or Gravity.CENTER_HORIZONTAL).apply { bottomMargin = dp(14) })
        card.addView(frame, LinearLayout.LayoutParams(-1, dp(300)).apply { topMargin = dp(6) })
        root.addView(card, FrameLayout.LayoutParams(-1, -2, Gravity.CENTER).apply {
            leftMargin = dp(16); rightMargin = dp(16)
        })
        setContentView(root)

        if (ImeCameraPermission.granted(this)) {
            startCamera()
        } else {
            requestPermissions(arrayOf(Manifest.permission.CAMERA), REQUEST_CAMERA)
        }
    }

    override fun onRequestPermissionsResult(
        requestCode: Int, permissions: Array<String>, grantResults: IntArray,
    ) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults)
        if (requestCode != REQUEST_CAMERA) return
        val granted = grantResults.isNotEmpty() && grantResults[0] == PackageManager.PERMISSION_GRANTED
        // NOTE: intentionally NOT resolving the IME overlay's permission
        // listener here. That listener is a one-shot bridge for the
        // CameraPermissionActivity hop; this activity owns the permission
        // result itself. Resolving it (the old code did) consumed the
        // listener with `granted == false` on denial, so the overlay's
        // resumeAfterPermission(false) re-ran begin() -> ensure() -> a
        // second permission activity -> a second resolve -> … and the
        // capture activity flashed once per loop iteration.
        if (granted) {
            startCamera()
        } else if (grantResults.isEmpty()) {
            // Empty result = request interrupted (process death / dialog
            // dismissed by the system). Stay in the foreground with an
            // explanation instead of finishing on a phantom denial.
            hint?.text = "相机权限申请未完成，请重试"
            shutter?.visibility = View.GONE
        } else {
            hint?.text = "需要相机权限才能拍照输入"
            deliver(ImePhotoCaptureBus.Outcome.Failed("需要相机权限才能拍照输入"))
            finish()
        }
    }

    /** CameraX preview; on any failure the system camera app is the fallback. */
    internal fun startCamera() {
        if (finished || usingSystemCamera) return
        val providerFuture = runCatching { ProcessCameraProvider.getInstance(this) }.getOrNull()
        if (providerFuture == null) {
            startSystemCameraFallback("相机启动失败")
            return
        }
        providerFuture.addListener({
            if (finished || usingSystemCamera) return@addListener
            val provider = runCatching { providerFuture.get() }.getOrNull()
            if (provider == null) {
                startSystemCameraFallback("相机启动失败")
                return@addListener
            }
            cameraProvider = provider
            val view = previewView ?: return@addListener
            val capture = ImageCapture.Builder()
                .setCaptureMode(ImageCapture.CAPTURE_MODE_MINIMIZE_LATENCY)
                .build()
            // Only publish `imageCapture` after a successful bind. The old
            // code assigned it before binding, so a failed bind left a
            // non-null but dead capture in place: the shutter then called
            // takePicture() on an unbound use case and onError -> fail() ->
            // finish() flashed the activity away instead of routing to the
            // system-camera fallback.
            val preview = Preview.Builder().build().also { it.setSurfaceProvider(view.surfaceProvider) }
            val selector = CameraSelector.Builder()
                .requireLensFacing(CameraSelector.LENS_FACING_BACK)
                .build()
            val bound = runCatching {
                provider.unbindAll()
                provider.bindToLifecycle(this, selector, preview, capture)
            }.getOrNull()
            if (bound == null) {
                imageCapture = null
                startSystemCameraFallback("无法打开相机")
                return@addListener
            }
            imageCapture = capture
            hint?.text = "把要识别的文字放进取景框"
        }, ContextCompat.getMainExecutor(this))
    }

    internal fun startSystemCameraFallback(reason: String) {
        if (finished || usingSystemCamera) return
        usingSystemCamera = true
        hint?.text = "$reason，正在打开系统相机…"
        val output = ImePhotoCapture.captureFile(this)
        val intent = ImePhotoCapture.systemCameraIntent(this, output)
        if (intent == null) {
            // No system camera answered at all: stay in the foreground with
            // the reason instead of finishing — an immediate finish() here
            // was indistinguishable from a crash flash.
            usingSystemCamera = false
            hint?.text = "$reason，相机不可用，请检查相机权限或设备"
            shutter?.text = "重试"
            shutter?.visibility = View.VISIBLE
            shutter?.setOnClickListener { resetForRetry() }
            return
        }
        ImePhotoCapture.storePendingOutput(output)
        // The system camera is a separate task: startActivityForResult from
        // this activity is unreliable on some OEMs (the result is dropped
        // when the capture activity is paused under the camera app, which
        // read as "flash then exit" with no result). resultCode delivery
        // via onActivityResult is kept as a best-effort path, and
        // onResume()/onPause() below poll the pending output file so the
        // flow completes even when the result callback never fires.
        kotlin.runCatching { startActivityForResult(intent, REQUEST_SYSTEM_CAMERA) }
            .onFailure { fail("无法打开相机：${it.message ?: "未知错误"}") }
    }

    /** Returns to the CameraX preview after a fallback failure, without finishing. */
    internal fun resetForRetry() {
        if (finished) return
        usingSystemCamera = false
        imageCapture = null
        ImePhotoCapture.storePendingOutput(null)
        window.decorView.removeCallbacks(systemCameraPoll)
        systemCameraPollAttempts = 0
        shutter?.visibility = View.VISIBLE
        shutter?.text = "拍照"
        shutter?.setOnClickListener { takePhoto() }
        hint?.text = "正在打开相机…"
        startCamera()
    }

    internal fun takePhoto() {
        if (capturing || finished) return
        val capture = imageCapture
        if (capture == null) {
            if (!usingSystemCamera) startSystemCameraFallback("相机尚未就绪")
            return
        }
        capturing = true
        shutter?.isEnabled = false
        hint?.text = "拍照中…"
        val output = ImePhotoCapture.captureFile(this)
        val options = ImageCapture.OutputFileOptions.Builder(output).build()
        capture.takePicture(options, ContextCompat.getMainExecutor(this),
            object : ImageCapture.OnImageSavedCallback {
                override fun onImageSaved(result: ImageCapture.OutputFileResults) {
                    capturing = false
                    recognizeFile(output)
                }

                override fun onError(exception: ImageCaptureException) {
                    capturing = false
                    shutter?.isEnabled = true
                    fail("拍照失败：${exception.message ?: "未知错误"}")
                }
            })
    }

    /**
     * While the system camera covers us, poll the pending output file.
     * `startActivityForResult` results are dropped by several OEM camera
     * apps when the caller is paused underneath them; without this the
     * capture activity sat invisible under the camera app and finished
     * (via onResume-cancel) the moment the user returned — the reported
     * "flash then exit". The file poll completes the flow regardless.
     */
    private val systemCameraPoll = object : Runnable {
        override fun run() {
            if (finished || !usingSystemCamera) return
            val output = ImePhotoCapture.pendingOutput()
            if (output != null && output.isFile && output.length() > 0L) {
                recognizeFile(output)
                return
            }
            // The user backed out of the system camera and the result was
            // dropped: stop polling and report the cancel instead of looping
            // forever in the foreground.
            if (++systemCameraPollAttempts >= SYSTEM_CAMERA_POLL_MAX_ATTEMPTS) {
                cancel()
                return
            }
            window.decorView.postDelayed(this, SYSTEM_CAMERA_POLL_MS)
        }
    }

    override fun onResume() {
        super.onResume()
        if (usingSystemCamera && !finished) {
            systemCameraPollAttempts = 0
            window.decorView.postDelayed(systemCameraPoll, SYSTEM_CAMERA_POLL_MS)
        }
    }

    override fun onPause() {
        window.decorView.removeCallbacks(systemCameraPoll)
        super.onPause()
    }

    @Deprecated("Legacy result API kept for the system-camera fallback on old devices")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        if (requestCode != REQUEST_SYSTEM_CAMERA) return
        if (resultCode == RESULT_OK) {
            val output = ImePhotoCapture.pendingOutput()
            if (output == null || !output.isFile || output.length() == 0L) {
                fail("照片读取失败，请重拍")
                return
            }
            recognizeFile(output)
            return
        }
        // RESULT_CANCELED is ambiguous here: the user may have backed out of
        // the system camera (genuine cancel) OR the OEM dropped the result
        // while the photo was actually written. Only treat it as a cancel
        // when no photo exists; otherwise recognise what was written.
        val output = ImePhotoCapture.pendingOutput()
        if (output != null && output.isFile && output.length() > 0L) {
            recognizeFile(output)
        } else {
            cancel()
        }
    }

    /** Decodes, rotates (EXIF), bounds and OCRs one captured file off the UI thread. */
    internal fun recognizeFile(file: File) {
        // onActivityResult and the onResume file poll can both observe the
        // same output file; recognise it exactly once.
        if (finished || recognizing) return
        recognizing = true
        usingSystemCamera = false
        window.decorView.removeCallbacks(systemCameraPoll)
        hint?.text = "识别中…"
        shutter?.visibility = View.GONE
        Thread {
            val bitmap = ImePhotoImages.loadBound(file.absolutePath)
            if (bitmap == null) {
                runOnUiThread { fail("照片读取失败，请重拍") }
                return@Thread
            }
            val engine = ImeOcrEngineFactory.create(this@ImeCameraCaptureActivity)
            val readiness = runCatching { engine.readiness() }.getOrElse {
                ImeOcrReadiness.Unavailable("识别引擎不可用：${it.message ?: it.javaClass.simpleName}")
            }
            if (!readiness.ready) {
                bitmap.recycle()
                runCatching { engine.close() }
                runOnUiThread { fail(readinessMessage(readiness)) }
                return@Thread
            }
            engine.recognize(bitmap) { result ->
                runCatching { engine.close() }
                result.onSuccess { blocks ->
                    runOnUiThread {
                        if (finished) { bitmap.recycle(); return@runOnUiThread }
                        val thumbnail = ImePhotoImages.thumbnail(bitmap)
                        if (bitmap !== thumbnail) bitmap.recycle()
                        if (ImePhotoCaptureBus.hasListener()) {
                            deliver(ImePhotoCaptureBus.Outcome.Recognized(thumbnail, blocks))
                        } else {
                            // Nobody will own the thumbnail: free it and let
                            // deliver() put the recognised text on the clipboard.
                            thumbnail.recycle()
                            deliver(ImePhotoCaptureBus.Outcome.Recognized(Bitmap.createBitmap(1, 1, Bitmap.Config.ARGB_8888), blocks))
                        }
                        finish()
                    }
                }.onFailure { error ->
                    bitmap.recycle()
                    runOnUiThread { fail(error.message ?: "识别失败，请重拍") }
                }
            }
        }.apply { name = "OpenLessPhotoCapture"; isDaemon = true }.start()
    }

    private fun readinessMessage(readiness: ImeOcrReadiness): String = when (readiness) {
        ImeOcrReadiness.Ready -> ""
        is ImeOcrReadiness.NeedsModel -> readiness.message
        is ImeOcrReadiness.NeedsPermission -> readiness.message
        is ImeOcrReadiness.Unavailable -> readiness.message
    }

    /**
     * Hands the outcome to the IME overlay. When nobody is listening (the
     * IME panel went away), recognised text is copied to the clipboard so
     * the capture is not lost.
     */
    internal fun deliver(outcome: ImePhotoCaptureBus.Outcome) {
        if (finished) return
        finished = true
        ImePhotoCapture.onOutcomeConsumed()
        if (ImePhotoCaptureBus.deliver(outcome)) return
        if (outcome is ImePhotoCaptureBus.Outcome.Recognized) {
            val text = ImeOcrSelection(outcome.blocks).text()
            if (text.isNotBlank()) {
                val clipboard = getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager
                clipboard?.setPrimaryClip(ClipData.newPlainText("OpenLess OCR", text))
                Toast.makeText(this, "输入法面板已关闭，识别文字已复制到剪贴板", Toast.LENGTH_LONG).show()
            }
        }
    }

    internal fun fail(message: String) {
        if (finished) return
        finished = true
        ImePhotoCapture.onOutcomeConsumed()
        ImePhotoCaptureBus.deliver(ImePhotoCaptureBus.Outcome.Failed(message))
        Toast.makeText(this, message, Toast.LENGTH_LONG).show()
        finish()
    }

    internal fun cancel() {
        if (finished) return
        finished = true
        ImePhotoCapture.onOutcomeConsumed()
        ImePhotoCaptureBus.deliver(ImePhotoCaptureBus.Outcome.Cancelled)
        finish()
    }

    override fun onDestroy() {
        window.decorView.removeCallbacks(systemCameraPoll)
        ImePhotoCapture.onOutcomeConsumed()
        runCatching { cameraProvider?.unbindAll() }
        cameraProvider = null
        imageCapture = null
        super.onDestroy()
    }

    private fun dp(value: Int) = (value * resources.displayMetrics.density + .5f).toInt()

    private companion object {
        const val REQUEST_CAMERA = 9104
        const val REQUEST_SYSTEM_CAMERA = 9105
        const val SYSTEM_CAMERA_POLL_MS = 400L
        const val SYSTEM_CAMERA_POLL_MAX_ATTEMPTS = 10
    }
}
