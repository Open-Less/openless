package com.openless.app

import android.Manifest
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Bitmap
import android.graphics.Color
import android.graphics.drawable.ColorDrawable
import android.graphics.drawable.GradientDrawable
import android.os.Bundle
import android.view.Gravity
import android.view.View
import android.view.WindowManager
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.TextView
import android.widget.Toast
import androidx.activity.ComponentActivity
import androidx.activity.OnBackPressedCallback
import androidx.camera.core.CameraSelector
import androidx.camera.core.ImageCapture
import androidx.camera.core.ImageCaptureException
import androidx.camera.core.Preview
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.camera.view.PreviewView
import androidx.core.content.ContextCompat
import java.io.File

/**
 * Floating photo-input card for "拍照输入".
 *
 * The manifest declares this activity translucent with `taskAffinity=""` and
 * `excludeFromRecents="true"`, and [ImePhotoCapture] starts it with
 * `FLAG_ACTIVITY_NEW_TASK | NO_ANIMATION`: it floats as a centred rounded card
 * above whatever app the user is typing in without ever pulling the OpenLess
 * main task forward, and finishing returns straight to the original editor
 * with the IME still connected.
 *
 * The whole flow lives in this single card:
 * 1. CAMERA: permission + CameraX preview + shutter (system camera fallback);
 * 2. RECOGNISING: OCR runs off the UI thread on the captured photo;
 * 3. RESULT: the original photo stays on screen with OCR bounding boxes
 *    overlaid; the user taps a block or presses and drags a rubber-band
 *    selection over the text they want, sees the selected preview at the
 *    bottom, and taps 「直接上屏」「润色后上屏」 or 「重拍」.
 *
 * Insertion still belongs to the IME service (it owns the InputConnection),
 * so the activity publishes a [ImePhotoCaptureBus.Outcome.Commit] before it
 * closes. When no IME listener is alive the selected text goes to the
 * clipboard instead of being lost.
 */
class ImeCameraCaptureActivity : ComponentActivity() {

    private var previewView: PreviewView? = null
    private var imageCapture: ImageCapture? = null
    private var cameraProvider: ProcessCameraProvider? = null
    private var captureFrame: FrameLayout? = null
    private var shutter: TextView? = null
    private var hint: TextView? = null
    private var resultPanel: ImeOcrResultPanel? = null
    private var usingSystemCamera = false
    private var capturing = false
    private var recognizing = false
    private var finished = false
    private var systemCameraPollAttempts = 0
    private var resultBitmap: Bitmap? = null

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        // Transparent floating dialog: the host app remains visible behind our
        // own scrim, and we never change the host window's insets or IME state.
        window.setBackgroundDrawable(ColorDrawable(Color.TRANSPARENT))
        window.statusBarColor = Color.TRANSPARENT
        @Suppress("DEPRECATION")
        window.navigationBarColor = Color.TRANSPARENT
        window.setDimAmount(0f)
        window.setWindowAnimations(0)
        window.setSoftInputMode(
            WindowManager.LayoutParams.SOFT_INPUT_STATE_UNCHANGED or
                WindowManager.LayoutParams.SOFT_INPUT_ADJUST_NOTHING,
        )
        window.decorView.setBackgroundColor(Color.TRANSPARENT)

        val root = FrameLayout(this).apply {
            setBackgroundColor(0xB3000000.toInt())
            tag = "ime-camera-capture-overlay"
        }
        val card = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            tag = "ime-camera-capture-card"
            background = GradientDrawable().apply {
                cornerRadius = dp(22).toFloat()
                setColor(Color.WHITE)
            }
            elevation = dp(12).toFloat()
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
            gravity = Gravity.CENTER_VERTICAL or Gravity.START
        }, LinearLayout.LayoutParams(0, dp(40), 1f))
        header.addView(TextView(this).apply {
            text = "✕"
            textSize = 16f
            gravity = Gravity.CENTER
            contentDescription = "关闭"
            setTextColor(Color.DKGRAY)
            isFocusable = true
            tag = "ime-camera-close"
            setOnClickListener { if (!finished) cancel() }
        }, LinearLayout.LayoutParams(dp(40), dp(40)))
        card.addView(header, LinearLayout.LayoutParams(-1, dp(40)))

        hint = TextView(this).apply {
            text = "正在打开相机…"
            textSize = 13f
            setTextColor(Color.DKGRAY)
            gravity = Gravity.CENTER
            tag = "ime-camera-hint"
        }
        card.addView(hint, LinearLayout.LayoutParams(-1, dp(28)))

        captureFrame = FrameLayout(this).apply {
            tag = "ime-camera-frame"
            background = GradientDrawable().apply {
                cornerRadius = dp(18).toFloat()
                setColor(Color.BLACK)
            }
            clipToOutline = true
        }
        previewView = PreviewView(this).apply {
            scaleType = PreviewView.ScaleType.FILL_CENTER
            tag = "ime-camera-preview"
        }
        captureFrame?.addView(previewView, FrameLayout.LayoutParams(-1, -1))
        shutter = TextView(this).apply {
            text = "拍照"
            textSize = 15f
            gravity = Gravity.CENTER
            setTextColor(Color.WHITE)
            tag = "ime-camera-shutter"
            background = GradientDrawable().apply {
                shape = GradientDrawable.OVAL
                setColor(Color.parseColor("#2563EB"))
            }
            isFocusable = true
            contentDescription = "拍照"
            setOnClickListener { takePhoto() }
        }
        captureFrame?.addView(shutter, FrameLayout.LayoutParams(
            dp(72), dp(72), Gravity.BOTTOM or Gravity.CENTER_HORIZONTAL,
        ).apply { bottomMargin = dp(14) })
        card.addView(captureFrame, LinearLayout.LayoutParams(-1, dp(280)).apply { topMargin = dp(6) })

        val panel = ImeOcrResultPanel(
            this,
            ImePalette.resolve(false),
            englishUi = false,
            onRetake = { retakeFromResult() },
            onInsert = { text, polished -> commitSelection(text, polished) },
        ).apply {
            visibility = View.GONE
        }
        resultPanel = panel
        card.addView(panel, LinearLayout.LayoutParams(-1, -2))

        val metrics = resources.displayMetrics
        val cardWidth = minOf((metrics.widthPixels * .92f).toInt(), dp(520)).coerceAtLeast(1)
        root.addView(card, FrameLayout.LayoutParams(cardWidth, -2, Gravity.CENTER))
        setContentView(root)

        onBackPressedDispatcher.addCallback(this, object : OnBackPressedCallback(true) {
            override fun handleOnBackPressed() {
                if (finished) return
                if (resultPanel?.visibility == View.VISIBLE) retakeFromResult() else cancel()
            }
        })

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
        // listener here. This activity owns its permission result.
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
            closeAndFinish()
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
            usingSystemCamera = false
            hint?.text = "$reason，相机不可用，请检查相机权限或设备"
            shutter?.text = "重试"
            shutter?.visibility = View.VISIBLE
            shutter?.setOnClickListener { resetForRetry() }
            return
        }
        ImePhotoCapture.storePendingOutput(output)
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
        showCaptureStep("正在打开相机…", "拍照")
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
     * apps when the caller is paused underneath them.
     */
    private val systemCameraPoll = object : Runnable {
        override fun run() {
            if (finished || !usingSystemCamera) return
            val output = ImePhotoCapture.pendingOutput()
            if (output != null && output.isFile && output.length() > 0L) {
                recognizeFile(output)
                return
            }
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
        val output = ImePhotoCapture.pendingOutput()
        if (output != null && output.isFile && output.length() > 0L) {
            recognizeFile(output)
        } else {
            cancel()
        }
    }

    /** Decodes, rotates (EXIF), bounds and OCRs one captured file off the UI thread. */
    internal fun recognizeFile(file: File) {
        if (finished || recognizing) return
        recognizing = true
        usingSystemCamera = false
        window.decorView.removeCallbacks(systemCameraPoll)
        hint?.text = "识别中…"
        shutter?.visibility = View.GONE
        Thread {
            val bitmap = ImePhotoImages.loadBound(file.absolutePath)
            if (bitmap == null) {
                runOnUiThread { recognizing = false; showCaptureError("照片读取失败，请重拍") }
                return@Thread
            }
            val engine = ImeOcrEngineFactory.create(this@ImeCameraCaptureActivity)
            val readiness = runCatching { engine.readiness() }.getOrElse {
                ImeOcrReadiness.Unavailable("识别引擎不可用：${it.message ?: it.javaClass.simpleName}")
            }
            if (!readiness.ready) {
                bitmap.recycle()
                runCatching { engine.close() }
                runOnUiThread { recognizing = false; showCaptureError(readinessMessage(readiness)) }
                return@Thread
            }
            engine.recognize(bitmap) { result ->
                runCatching { engine.close() }
                result.onSuccess { blocks ->
                    runOnUiThread {
                        recognizing = false
                        if (finished) { bitmap.recycle(); return@runOnUiThread }
                        showResult(bitmap, blocks)
                    }
                }.onFailure { error ->
                    bitmap.recycle()
                    runOnUiThread { recognizing = false; showCaptureError(error.message ?: "识别失败，请重拍") }
                }
            }
        }.apply { name = "OpenLessPhotoCapture"; isDaemon = true }.start()
    }

    /**
     * Keeps the captured photo on screen and hands it to the selection panel:
     * bounding boxes over the original image, drag/tap selection, bottom
     * preview and 「重拍 / 直接上屏 / 润色后上屏」.
     */
    internal fun showResult(bitmap: Bitmap, blocks: List<ImeOcrBlock>) {
        if (finished) { bitmap.recycle(); return }
        runCatching { cameraProvider?.unbindAll() }
        imageCapture = null
        resultBitmap?.recycle()
        resultBitmap = bitmap
        captureFrame?.visibility = View.GONE
        shutter?.visibility = View.GONE
        hint?.visibility = View.GONE
        resultPanel?.visibility = View.VISIBLE
        resultPanel?.show(bitmap, blocks)
    }

    private fun showCaptureError(message: String) {
        resultPanel?.clear()
        resultBitmap?.recycle()
        resultBitmap = null
        showCaptureStep(message, "重拍")
        startCamera()
    }

    private fun showCaptureStep(message: String, shutterLabel: String) {
        hint?.visibility = View.VISIBLE
        hint?.text = message
        captureFrame?.visibility = View.VISIBLE
        previewView?.visibility = View.VISIBLE
        shutter?.visibility = View.VISIBLE
        shutter?.isEnabled = true
        shutter?.text = shutterLabel
        shutter?.setOnClickListener { takePhoto() }
        resultPanel?.visibility = View.GONE
    }

    /** Returns from the result view to the live camera inside the same card. */
    internal fun retakeFromResult() {
        if (finished) return
        resultPanel?.clear()
        resultBitmap?.recycle()
        resultBitmap = null
        usingSystemCamera = false
        capturing = false
        recognizing = false
        ImePhotoCapture.storePendingOutput(null)
        window.decorView.removeCallbacks(systemCameraPoll)
        systemCameraPollAttempts = 0
        showCaptureStep("正在打开相机…", "拍照")
        startCamera()
    }

    /** The result panel's 「直接上屏」/「润色后上屏」 action. */
    internal fun commitSelection(text: String, polished: Boolean) {
        if (finished) return
        deliver(ImePhotoCaptureBus.Outcome.Commit(text, polished))
        closeAndFinish()
    }

    private fun readinessMessage(readiness: ImeOcrReadiness): String = when (readiness) {
        ImeOcrReadiness.Ready -> ""
        is ImeOcrReadiness.NeedsModel -> readiness.message
        is ImeOcrReadiness.NeedsPermission -> readiness.message
        is ImeOcrReadiness.Unavailable -> readiness.message
    }

    /**
     * Hands the outcome to the IME service. When nobody is listening (the IME
     * went away), selected/recognised text is copied to the clipboard so the
     * capture is not lost.
     */
    internal fun deliver(outcome: ImePhotoCaptureBus.Outcome) {
        if (finished) return
        finished = true
        ImePhotoCapture.onOutcomeConsumed()
        if (ImePhotoCaptureBus.deliver(outcome)) return
        val text = when (outcome) {
            is ImePhotoCaptureBus.Outcome.Recognized -> ImeOcrSelection(outcome.blocks).text()
            is ImePhotoCaptureBus.Outcome.Commit -> outcome.text
            else -> ""
        }
        if (text.isNotBlank()) {
            val clipboard = getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager
            clipboard?.setPrimaryClip(ClipData.newPlainText("OpenLess OCR", text))
            Toast.makeText(this, "输入法面板已关闭，识别文字已复制到剪贴板", Toast.LENGTH_LONG).show()
        }
    }

    internal fun fail(message: String) {
        if (finished) return
        deliver(ImePhotoCaptureBus.Outcome.Failed(message))
        Toast.makeText(this, message, Toast.LENGTH_LONG).show()
        closeAndFinish()
    }

    internal fun cancel() {
        if (finished) return
        deliver(ImePhotoCaptureBus.Outcome.Cancelled)
        closeAndFinish()
    }

    private fun closeAndFinish() {
        if (isFinishing) return
        @Suppress("DEPRECATION")
        overridePendingTransition(0, 0)
        finish()
    }

    override fun onDestroy() {
        // If the system destroyed the card before the user committed or
        // cancelled, still release the IME-side in-flight guard/listener.
        if (!finished) deliver(ImePhotoCaptureBus.Outcome.Cancelled)
        window.decorView.removeCallbacks(systemCameraPoll)
        ImePhotoCapture.onOutcomeConsumed()
        resultPanel?.clear()
        resultBitmap?.recycle()
        resultBitmap = null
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
