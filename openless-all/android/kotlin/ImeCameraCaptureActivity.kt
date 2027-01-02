package com.openless.app

import android.Manifest
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Bitmap
import android.graphics.Color
import android.graphics.Outline
import android.graphics.drawable.ColorDrawable
import android.graphics.drawable.GradientDrawable
import android.os.Bundle
import android.view.Gravity
import android.view.View
import android.view.ViewOutlineProvider
import android.view.WindowManager
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.TextView
import android.widget.Toast
import androidx.activity.ComponentActivity
import androidx.activity.OnBackPressedCallback
import androidx.camera.core.AspectRatio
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
 * 1. CAMERA: the card opens straight into the live CameraX preview (no
 *    extra "start camera" tap). The preview area is sized to the camera's
 *    real output ratio (16:9 / 4:3, sensor rotation applied) and clipped to
 *    the rounded card outline; the shutter stays disabled until the bind
 *    succeeds, then one tap captures immediately.
 * 2. RECOGNISING: OCR runs off the UI thread on the captured photo.
 * 3. RESULT: the original photo stays on screen with translucent text boxes
 *    overlaid at each OCR block's exact coordinates; the user taps a box or
 *    presses and drags a rubber-band selection over the text they want, and
 *    the bottom row offers 「润色」「直接上屏」「取消」 in one screen.
 *
 * Insertion still belongs to the IME service (it owns the InputConnection),
 * so the activity publishes a [ImePhotoCaptureBus.Outcome.Commit] before it
 * closes after a confirmed insert. If the IME listener is unavailable or the
 * target cannot be verified, the result remains on this card for retry.
 */
class ImeCameraCaptureActivity : ComponentActivity() {

    private var previewView: PreviewView? = null
    private var imageCapture: ImageCapture? = null
    private var cameraProvider: ProcessCameraProvider? = null
    private var boundPreview: Preview? = null
    private var captureFrame: FrameLayout? = null
    private var cardView: LinearLayout? = null
    private var shutter: TextView? = null
    private var hint: TextView? = null
    private var resultPanel: ImeOcrResultPanel? = null
    private var usingSystemCamera = false
    private var capturing = false
    private var recognizing = false
    @Volatile private var finished = false
    private var pendingCapture: File? = null

    private fun releaseCapture(file: File, delete: Boolean) {
        if (pendingCapture == file) pendingCapture = null
        if (ImePhotoCapture.pendingOutput() == file) ImePhotoCapture.storePendingOutput(null)
        if (delete) file.delete()
    }
    private var cameraStarting = false
    private var cameraBound = false
    private var systemCameraPollAttempts = 0
    private var resolutionPollAttempts = 0
    private var resultBitmap: Bitmap? = null
    private var previewAspect = ImeCameraCardGeometry.RATIO_4_3_PORTRAIT
    private var maxCardWidth = 1
    private var cardPadding = 0
    private var maxPreviewWidth = 1
    private var maxPreviewHeight = 1
    private val ocrEngineLock = Any()
    private val ocrEngineReady = java.util.concurrent.CompletableFuture<ImeOcrEngine?>()
    @Volatile private var ocrEngine: ImeOcrEngine? = null
    @Volatile private var ocrWarmStarted = false
    @Volatile private var destroyed = false
    private var resultGeneration = 0L
    private var polishRequest: ImeOcrPolish.Request? = null
    /** True once a Commit is INSERTED-confirmed; onDestroy must not also send Cancelled for the same capture. */
    private var commitStaged = false
    /** True while one Commit attempt is in flight; blocks a second delivery until it resolves (anti-duplicate). */
    private var commitInFlight = false

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        // Transparent floating window: the host app remains visible behind our
        // own scrim, and we never change the host window's insets or IME state.
        window.setBackgroundDrawable(ColorDrawable(Color.TRANSPARENT))
        window.statusBarColor = Color.TRANSPARENT
        @Suppress("DEPRECATION")
        window.navigationBarColor = Color.TRANSPARENT
        window.setDimAmount(0f)
        window.setWindowAnimations(0)
        window.setSoftInputMode(
            // The capture card owns focus while it is visible. Asking for an
            // unchanged IME state lets Android reopen the keyboard over the
            // lower half of the camera on some hosts.
            WindowManager.LayoutParams.SOFT_INPUT_STATE_ALWAYS_HIDDEN or
                WindowManager.LayoutParams.SOFT_INPUT_ADJUST_NOTHING,
        )
        window.decorView.setBackgroundColor(Color.TRANSPARENT)

        val metrics = resources.displayMetrics
        val portrait = metrics.widthPixels <= metrics.heightPixels
        maxCardWidth = minOf((metrics.widthPixels * .92f).toInt(), dp(520)).coerceAtLeast(1)
        cardPadding = dp(16)
        maxPreviewWidth = (maxCardWidth - 2 * cardPadding).coerceAtLeast(1)
        maxPreviewHeight = (metrics.heightPixels * .62f).toInt().coerceAtLeast(dp(160))
        previewAspect = ImeCameraCardGeometry.defaultDisplayAspect(portrait)
        val initialBox = ImeCameraCardGeometry.fitPreviewBox(maxPreviewWidth, maxPreviewHeight, previewAspect)
        val initialCardWidth = (initialBox.first + 2 * cardPadding).coerceAtMost(maxCardWidth).coerceAtLeast(1)

        val root = FrameLayout(this).apply {
            setBackgroundColor(SCRIM_COLOR)
            tag = "ime-camera-capture-overlay"
            clipChildren = false
            clipToPadding = false
        }
        val cardRadius = dp(22).toFloat()
        val card = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            tag = "ime-camera-capture-card"
            background = GradientDrawable().apply {
                cornerRadius = cardRadius
                setColor(Color.WHITE)
            }
            // Clip content + elevation shadow to the exact rounded outline so
            // the card edge, shadow and full-screen scrim stay flush.
            clipToOutline = true
            outlineProvider = roundedOutline(cardRadius)
            elevation = dp(12).toFloat()
            setPadding(cardPadding, dp(12), cardPadding, dp(12))
        }
        cardView = card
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

        val frameRadius = dp(18).toFloat()
        captureFrame = FrameLayout(this).apply {
            tag = "ime-camera-frame"
            background = GradientDrawable().apply {
                cornerRadius = frameRadius
                setColor(Color.BLACK)
            }
            // COMPATIBLE PreviewView (TextureView) obeys this rounded clipping;
            // the default SurfaceView implementation punches square corners
            // through the rounded frame and breaks scrim/shadow alignment.
            clipToOutline = true
            outlineProvider = roundedOutline(frameRadius)
        }
        previewView = PreviewView(this).apply {
            // FIT_CENTER never crops: with the frame already matching the
            // camera ratio the live picture fills every pixel edge-to-edge.
            scaleType = PreviewView.ScaleType.FIT_CENTER
            implementationMode = PreviewView.ImplementationMode.COMPATIBLE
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
            isEnabled = false
            alpha = .55f
            setOnClickListener { takePhoto() }
        }
        captureFrame?.addView(shutter, FrameLayout.LayoutParams(
            dp(72), dp(72), Gravity.BOTTOM or Gravity.CENTER_HORIZONTAL,
        ).apply { bottomMargin = dp(14) })
        card.addView(captureFrame, LinearLayout.LayoutParams(initialBox.first, initialBox.second).apply {
            gravity = Gravity.CENTER_HORIZONTAL
            topMargin = dp(6)
        })

        val panel = ImeOcrResultPanel(
            this,
            ImePalette.resolve(false),
            englishUi = false,
            onRetake = { retakeFromResult() },
            onInsert = { text, polished -> commitSelection(text, polished) },
            onCancel = { cancel() },
            onInsertWithLayout = { text, polished, layout -> onPanelInsert(text, polished, layout) },
        ).apply {
            visibility = View.GONE
        }
        resultPanel = panel
        card.addView(panel, LinearLayout.LayoutParams(-1, -2))

        root.addView(card, FrameLayout.LayoutParams(initialCardWidth, -2, Gravity.CENTER))
        setContentView(root)

        onBackPressedDispatcher.addCallback(this, object : OnBackPressedCallback(true) {
            override fun handleOnBackPressed() {
                if (finished) return
                if (resultPanel?.visibility == View.VISIBLE) retakeFromResult() else cancel()
            }
        })

        // Warm the OCR recognizer on a worker thread while the camera preview
        // opens so the first shutter tap does not pay recognizer/model init.
        // Photo input leaves the host IME visibility unchanged while the
        // capture card is foregrounded.
        warmUpOcrEngine()

        // Open straight into the live preview: no second "start camera" tap.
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
        if (finished || usingSystemCamera || cameraStarting) return
        if (!ImeCameraPermission.granted(this)) return
        cameraStarting = true
        cameraBound = false
        boundPreview = null
        captureFrame?.visibility = View.VISIBLE
        previewView?.visibility = View.VISIBLE
        shutter?.visibility = View.VISIBLE
        shutter?.text = "拍照"
        shutter?.isEnabled = false
        shutter?.alpha = .55f
        shutter?.setOnClickListener { takePhoto() }
        hint?.visibility = View.VISIBLE
        hint?.text = "正在打开相机…"
        val providerFuture = runCatching { ProcessCameraProvider.getInstance(this) }.getOrNull()
        if (providerFuture == null) {
            cameraStarting = false
            startSystemCameraFallback("相机启动失败")
            return
        }
        providerFuture.addListener({
            if (finished || usingSystemCamera) {
                cameraStarting = false
                return@addListener
            }
            val provider = runCatching { providerFuture.get() }.getOrNull()
            if (provider == null) {
                cameraStarting = false
                startSystemCameraFallback("相机启动失败")
                return@addListener
            }
            cameraProvider = provider
            val view = previewView
            if (view == null) {
                cameraStarting = false
                return@addListener
            }
            // Pin both use cases to the same target ratio so the captured
            // photo matches what the live preview showed; the preview frame
            // is then sized to the resolution CameraX actually binds.
            val capture = ImageCapture.Builder()
                .setCaptureMode(ImageCapture.CAPTURE_MODE_MINIMIZE_LATENCY)
                .setTargetAspectRatio(AspectRatio.RATIO_4_3)
                .build()
            val preview = Preview.Builder()
                .setTargetAspectRatio(AspectRatio.RATIO_4_3)
                .build()
                .also { it.setSurfaceProvider(view.surfaceProvider) }
            val selector = CameraSelector.Builder()
                .requireLensFacing(CameraSelector.LENS_FACING_BACK)
                .build()
            val bound = runCatching {
                provider.unbindAll()
                provider.bindToLifecycle(this, selector, preview, capture)
            }.getOrNull()
            cameraStarting = false
            if (bound == null) {
                imageCapture = null
                cameraBound = false
                boundPreview = null
                startSystemCameraFallback("无法打开相机")
                return@addListener
            }
            imageCapture = capture
            cameraBound = true
            boundPreview = preview
            resolutionPollAttempts = 0
            shutter?.isEnabled = true
            shutter?.alpha = 1f
            shutter?.text = "拍照"
            hint?.text = "实时预览已开启，点击快门拍照"
            observePreviewAspect(preview)
        }, ContextCompat.getMainExecutor(this))
    }

    /**
     * CameraX publishes the bound preview resolution shortly after the
     * surface request completes. Poll briefly (bounded) and resize the card to
     * that exact ratio; a 16:9 buffer and a 4:3 buffer both fit without crop.
     */
    private fun observePreviewAspect(preview: Preview) {
        if (finished || usingSystemCamera) return
        val info = preview.resolutionInfo
        if (info != null && info.resolution.width > 0 && info.resolution.height > 0) {
            val aspect = ImeCameraCardGeometry.displayAspect(
                info.resolution.width, info.resolution.height, info.rotationDegrees,
            )
            applyPreviewAspect(aspect)
            return
        }
        if (resolutionPollAttempts++ >= PREVIEW_RESOLUTION_MAX_ATTEMPTS) return
        window.decorView.postDelayed({
            if (!finished && boundPreview === preview) observePreviewAspect(preview)
        }, PREVIEW_RESOLUTION_POLL_MS)
    }

    /** Applies a display width/height ratio to the live preview card. */
    internal fun applyPreviewAspect(aspect: Float) {
        val safe = ImeCameraCardGeometry.sanitizeAspect(aspect) ?: return
        previewAspect = safe
        if (resultPanel?.visibility == View.VISIBLE) return
        applyPreviewGeometry()
    }

    private fun applyPreviewGeometry() {
        val box = ImeCameraCardGeometry.fitPreviewBox(maxPreviewWidth, maxPreviewHeight, previewAspect)
        captureFrame?.layoutParams = LinearLayout.LayoutParams(box.first, box.second).apply {
            gravity = Gravity.CENTER_HORIZONTAL
            topMargin = dp(6)
        }
        val card = cardView ?: return
        val lp = card.layoutParams as? FrameLayout.LayoutParams ?: return
        val target = (box.first + 2 * cardPadding).coerceAtMost(maxCardWidth).coerceAtLeast(1)
        if (lp.width != target) {
            lp.width = target
            card.layoutParams = lp
        }
        captureFrame?.requestLayout()
    }

    private fun setCardFullWidth() {
        val card = cardView ?: return
        val lp = card.layoutParams as? FrameLayout.LayoutParams ?: return
        if (lp.width != maxCardWidth) {
            lp.width = maxCardWidth
            card.layoutParams = lp
        }
    }

    internal fun startSystemCameraFallback(reason: String) {
        if (finished || usingSystemCamera) return
        usingSystemCamera = true
        cameraStarting = false
        cameraBound = false
        boundPreview = null
        hint?.visibility = View.VISIBLE
        hint?.text = "$reason，正在打开系统相机…"
        val output = ImePhotoCapture.captureFile(this)
        val intent = ImePhotoCapture.systemCameraIntent(this, output)
        if (intent == null) {
            usingSystemCamera = false
            hint?.text = "$reason，相机不可用，请检查相机权限或设备"
            shutter?.text = "重试"
            shutter?.isEnabled = true
            shutter?.alpha = 1f
            shutter?.visibility = View.VISIBLE
            shutter?.setOnClickListener { resetForRetry() }
            return
        }
        pendingCapture = output
        ImePhotoCapture.storePendingOutput(output)
        kotlin.runCatching { startActivityForResult(intent, REQUEST_SYSTEM_CAMERA) }
            .onFailure { fail("无法打开相机：${it.message ?: "未知错误"}") }
    }

    /** Returns to the CameraX preview after a fallback failure, without finishing. */
    internal fun resetForRetry() {
        if (finished) return
        usingSystemCamera = false
        imageCapture = null
        cameraBound = false
        boundPreview = null
        cameraStarting = false
        pendingCapture?.let { releaseCapture(it, delete = true) }
        window.decorView.removeCallbacks(systemCameraPoll)
        systemCameraPollAttempts = 0
        showCaptureStep("正在打开相机…", "拍照")
        startCamera()
    }

    internal fun takePhoto() {
        if (capturing || finished || recognizing) return
        val capture = imageCapture
        if (capture == null) {
            if (!usingSystemCamera) {
                hint?.visibility = View.VISIBLE
                hint?.text = if (cameraStarting) "相机启动中…" else "相机尚未就绪，请稍候"
            }
            return
        }
        capturing = true
        shutter?.isEnabled = false
        shutter?.alpha = .55f
        hint?.text = "拍照中…"
        val output = ImePhotoCapture.captureFile(this)
        pendingCapture = output
        val options = ImageCapture.OutputFileOptions.Builder(output).build()
        capture.takePicture(options, ContextCompat.getMainExecutor(this),
            object : ImageCapture.OnImageSavedCallback {
                override fun onImageSaved(result: ImageCapture.OutputFileResults) {
                    capturing = false
                    recognizeFile(output)
                }

                override fun onError(exception: ImageCaptureException) {
                    capturing = false
                    releaseCapture(output, delete = true)
                    shutter?.isEnabled = true
                    shutter?.alpha = 1f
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
        } else if (!finished && !cameraBound && !cameraStarting && !recognizing &&
            resultPanel?.visibility != View.VISIBLE && ImeCameraPermission.granted(this)) {
            // Recover a preview that has not bound yet (e.g. permission granted
            // while away) without ever requiring a manual "start" tap.
            startCamera()
        }
    }

    override fun onPause() {
        window.decorView.removeCallbacks(systemCameraPoll)
        super.onPause()
    }

    @Deprecated("Legacy result API kept for the system-camera fallback on old devices")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        if (requestCode != REQUEST_SYSTEM_CAMERA || finished || !usingSystemCamera) return
        usingSystemCamera = false
        window.decorView.removeCallbacks(systemCameraPoll)
        // A camera can write a temporary JPEG before the user presses Back.
        // Only a missing callback uses polling; an explicit cancellation wins.
        if (resultCode != RESULT_OK) {
            cancel()
            return
        }
        val output = ImePhotoCapture.pendingOutput()
        if (output != null && output.isFile && output.length() > 0L) {
            recognizeFile(output)
        } else {
            fail("照片读取失败，请重拍")
        }
    }

    /** Decodes, rotates (EXIF), bounds and OCRs one captured file off the UI thread. */
    internal fun recognizeFile(file: File) {
        if (finished || destroyed) {
            releaseCapture(file, delete = true)
            return
        }
        if (recognizing) return
        releaseCapture(file, delete = false)
        recognizing = true
        usingSystemCamera = false
        cameraStarting = false
        cameraBound = false
        boundPreview = null
        window.decorView.removeCallbacks(systemCameraPoll)
        hint?.text = "识别中…"
        shutter?.visibility = View.GONE
        Thread {
            val bitmap = ImePhotoImages.loadBound(file.absolutePath)
            if (bitmap == null) {
                runOnUiThread { recognizing = false; showCaptureError("照片读取失败，请重拍") }
                return@Thread
            }
            val engine = obtainOcrEngine() ?: run { bitmap.recycle(); return@Thread }
            val readiness = runCatching { engine.readiness() }.getOrElse {
                ImeOcrReadiness.Unavailable("识别引擎不可用：${it.message ?: it.javaClass.simpleName}")
            }
            if (!readiness.ready) {
                bitmap.recycle()
                runOnUiThread { recognizing = false; showCaptureError(readinessMessage(readiness)) }
                return@Thread
            }
            engine.recognize(bitmap) { result ->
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
     * translucent OCR text boxes at the exact block coordinates, drag/tap
     * selection, summary and the bottom 「润色 / 直接上屏 / 取消」 actions.
     */
    internal fun showResult(bitmap: Bitmap, blocks: List<ImeOcrBlock>) {
        if (finished) { bitmap.recycle(); return }
        resultGeneration++
        runCatching { cameraProvider?.unbindAll() }
        imageCapture = null
        cameraStarting = false
        cameraBound = false
        boundPreview = null
        capturing = false
        recognizing = false
        usingSystemCamera = false
        resultBitmap?.recycle()
        resultBitmap = bitmap
        captureFrame?.visibility = View.GONE
        shutter?.visibility = View.GONE
        hint?.visibility = View.GONE
        setCardFullWidth()
        resultPanel?.visibility = View.VISIBLE
        resultPanel?.show(bitmap, blocks)
    }

    private fun showCaptureError(message: String) {
        resultPanel?.clear()
        resultBitmap?.recycle()
        resultBitmap = null
        cameraStarting = false
        cameraBound = false
        boundPreview = null
        showCaptureStep(message, "重拍")
        startCamera()
    }

    private fun showCaptureStep(message: String, shutterLabel: String) {
        hint?.visibility = View.VISIBLE
        hint?.text = message
        captureFrame?.visibility = View.VISIBLE
        previewView?.visibility = View.VISIBLE
        shutter?.visibility = View.VISIBLE
        shutter?.isEnabled = false
        shutter?.alpha = .55f
        shutter?.text = shutterLabel
        shutter?.setOnClickListener { takePhoto() }
        resultPanel?.visibility = View.GONE
        applyPreviewGeometry()
    }

    /** Returns from the result view to the live camera inside the same card. */
    internal fun retakeFromResult() {
        if (finished) return
        invalidatePolishResult()
        resultPanel?.clear()
        resultBitmap?.recycle()
        resultBitmap = null
        usingSystemCamera = false
        capturing = false
        recognizing = false
        cameraStarting = false
        cameraBound = false
        boundPreview = null
        pendingCapture?.let { releaseCapture(it, delete = true) }
        window.decorView.removeCallbacks(systemCameraPoll)
        systemCameraPollAttempts = 0
        showCaptureStep("正在打开相机…", "拍照")
        startCamera()
    }

    /** The result panel's 「直接上屏」/「润色」 action. */
    internal fun commitSelection(text: String, polished: Boolean, layout: ImeOcrLayout = ImeOcrLayout.Empty) {
        if (finished) return
        if (polished) {
            onPanelInsert(text, true, layout)
            return
        }
        deliverCommit(text, layout)
    }

    /**
     * 「润色」 runs through the OCR-local polish runner so the selected boxes'
     * normalized coordinates reach the model as layout context. Failures keep
     * the card open with the original selection intact.
     */
    private fun onPanelInsert(text: String, polished: Boolean, layout: ImeOcrLayout) {
        if (finished) return
        if (!polished) {
            deliverCommit(text, layout)
            return
        }
        val panel = resultPanel ?: return
        val generation = resultGeneration
        panel.setBusy(true, polishing = true)
        polishRequest = ImeOcrPolish.polishOutcome(text, layout, this) { outcome ->
            window.decorView.post {
                if (finished || generation != resultGeneration || resultPanel !== panel) return@post
                polishRequest = null
                panel.setBusy(false)
                when (outcome) {
                    is ImeOcrPolishOutcome.Success -> {
                        val polishedText = outcome.text.trim()
                        if (polishedText.isEmpty()) {
                            Toast.makeText(this, ImeOcrPolish.failureMessage(ImeOcrPolishFailure.NO_RESULT), Toast.LENGTH_LONG).show()
                        } else {
                            deliverCommit(polishedText, layout)
                        }
                    }
                    is ImeOcrPolishOutcome.Failed ->
                        Toast.makeText(this, ImeOcrPolish.failureMessage(outcome.reason), Toast.LENGTH_LONG).show()
                }
            }
        }
    }

    private fun deliverCommit(text: String, layout: ImeOcrLayout) {
        val panel = resultPanel ?: return
        if (finished || commitInFlight || commitStaged) return
        panel.setBusy(true)
        commitInFlight = true
        // A completion may fire synchronously inside deliver() (same call
        // stack): capture it and apply it only after deliver() returns, so
        // a synchronous RETRY/UNCONFIRMED keeps the card open rather than
        // racing the stage/finish decision. Async completions keep the
        // legacy timing: finish only on INSERTED (the service owns the
        // pending retry while/after the card closes; text is never lost
        // because RETRY/UNCONFIRMED/undelivered all keep the card open).
        var inDeliver = true
        var syncResult: ImePhotoCaptureBus.CommitResult? = null
        val delivered = ImePhotoCaptureBus.deliver(ImePhotoCaptureBus.Outcome.Commit(
            text = text,
            polished = false,
            layoutContext = if (text == layout.text) layout.polishContext() else "",
            completion = { result -> runOnUiThread {
                if (inDeliver) {
                    if (syncResult == null) syncResult = result
                    return@runOnUiThread
                }
                if (finished || resultPanel !== panel) return@runOnUiThread
                when (result) {
                    ImePhotoCaptureBus.CommitResult.INSERTED -> {
                        finished = true
                        commitStaged = true
                        commitInFlight = false
                        ImePhotoCapture.onOutcomeConsumed()
                        closeAndFinish()
                    }
                    ImePhotoCaptureBus.CommitResult.RETRY -> {
                        commitInFlight = false
                        panel.setBusy(false)
                        Toast.makeText(this, "输入位置暂不可用，识别结果已保留，可重试", Toast.LENGTH_LONG).show()
                    }
                    ImePhotoCaptureBus.CommitResult.UNCONFIRMED -> {
                        panel.setBusy(true)
                        Toast.makeText(this, "上屏结果无法确认，已保留识别内容且不会重复提交", Toast.LENGTH_LONG).show()
                    }
                }
            } },
        ))
        inDeliver = false
        if (!delivered) {
            commitInFlight = false
            panel.setBusy(false)
            Toast.makeText(this, "输入法暂不可用，识别结果已保留，可重试", Toast.LENGTH_LONG).show()
            return
        }
        when (syncResult) {
            null -> Unit // async completion pending; panel stays busy (anti-duplicate)
            ImePhotoCaptureBus.CommitResult.INSERTED -> {
                finished = true
                commitStaged = true
                commitInFlight = false
                ImePhotoCapture.onOutcomeConsumed()
                closeAndFinish()
            }
            ImePhotoCaptureBus.CommitResult.RETRY -> {
                commitInFlight = false
                panel.setBusy(false)
                Toast.makeText(this, "输入位置暂不可用，识别结果已保留，可重试", Toast.LENGTH_LONG).show()
            }
            ImePhotoCaptureBus.CommitResult.UNCONFIRMED -> {
                panel.setBusy(true)
                Toast.makeText(this, "上屏结果无法确认，已保留识别内容且不会重复提交", Toast.LENGTH_LONG).show()
            }
        }
    }

    /** Loads the OCR engine on a worker thread while the preview opens. */
    private fun warmUpOcrEngine() {
        synchronized(ocrEngineLock) {
            if (ocrWarmStarted || finished || destroyed) return
            ocrWarmStarted = true
        }
        Thread {
            val engine = runCatching { ImeOcrEngineFactory.create(applicationContext) }.getOrNull()
            val accepted = synchronized(ocrEngineLock) {
                if (destroyed || finished || engine == null || ocrEngine != null) false else {
                    ocrEngine = engine
                    true
                }
            }
            if (!accepted) {
                runCatching { engine?.close() }
                ocrEngineReady.complete(null)
                return@Thread
            }
            ocrEngineReady.complete(engine)
            val ready = runCatching { engine!!.readiness() }.getOrNull()?.ready == true
            if (ready) runCatching { engine!!.warmUp() }
        }.apply { name = "OpenLessOcrWarmup"; isDaemon = true }.start()
    }

    /** Returns the warmed engine, waiting briefly if the warm-up thread is still creating it. */
    private fun obtainOcrEngine(): ImeOcrEngine? {
        ocrEngine?.let { return it }
        if (ocrWarmStarted) {
            runCatching { ocrEngineReady.get(2, java.util.concurrent.TimeUnit.SECONDS) }
            ocrEngine?.let { return it }
        }
        synchronized(ocrEngineLock) {
            ocrEngine?.let { return it }
            if (destroyed || finished) return null
            ocrWarmStarted = true
            val engine = ImeOcrEngineFactory.create(applicationContext)
            ocrEngine = engine
            ocrEngineReady.complete(engine)
            return engine
        }
    }

    private fun readinessMessage(readiness: ImeOcrReadiness): String = when (readiness) {
        ImeOcrReadiness.Ready -> ""
        is ImeOcrReadiness.NeedsModel -> readiness.message
        is ImeOcrReadiness.NeedsPermission -> readiness.message
        is ImeOcrReadiness.Unavailable -> readiness.message
    }

    /**
     * Hands non-commit outcomes to the IME service. OCR text is never copied
     * automatically when the service is unavailable.
     */
    internal fun deliver(outcome: ImePhotoCaptureBus.Outcome) {
        if (finished) return
        finished = true
        invalidatePolishResult()
        pendingCapture?.let { releaseCapture(it, delete = true) }
        ImePhotoCapture.onOutcomeConsumed()
        ImePhotoCaptureBus.deliver(outcome)
    }

    internal fun fail(message: String) {
        if (finished) return
        deliver(ImePhotoCaptureBus.Outcome.Failed(message))
        Toast.makeText(this, message, Toast.LENGTH_LONG).show()
        closeAndFinish()
    }

    internal fun cancel() {
        if (finished) return
        invalidatePolishResult()
        deliver(ImePhotoCaptureBus.Outcome.Cancelled)
        closeAndFinish()
    }

    private fun invalidatePolishResult() {
        resultGeneration++
        polishRequest?.cancel()
        polishRequest = null
        resultPanel?.setBusy(false)
    }

    private fun closeAndFinish() {
        if (isFinishing) return
        @Suppress("DEPRECATION")
        overridePendingTransition(0, 0)
        finish()
    }

    private fun roundedOutline(radius: Float) = object : ViewOutlineProvider() {
        override fun getOutline(view: View, outline: Outline) {
            if (view.width <= 0 || view.height <= 0) outline.setEmpty()
            else outline.setRoundRect(0, 0, view.width, view.height, radius)
        }
    }

    override fun onDestroy() {
        // If the system destroyed the card before the user committed or
        // cancelled, still release the IME-side in-flight guard/listener.
        invalidatePolishResult()
        if (!finished && !commitStaged) deliver(ImePhotoCaptureBus.Outcome.Cancelled)
        window.decorView.removeCallbacks(systemCameraPoll)
        boundPreview = null
        pendingCapture?.let { releaseCapture(it, delete = true) }
        ImePhotoCapture.onOutcomeConsumed()
        resultPanel?.clear()
        resultBitmap?.recycle()
        resultBitmap = null
        runCatching { cameraProvider?.unbindAll() }
        cameraProvider = null
        imageCapture = null
        cameraBound = false
        cameraStarting = false
        synchronized(ocrEngineLock) {
            destroyed = true
            val engine = ocrEngine
            ocrEngine = null
            runCatching { engine?.close() }
        }
        if (!ocrEngineReady.isDone) ocrEngineReady.complete(null)
        // No-op unless the host explicitly hid the IME for this capture.
        ImeOcrKeyboardGate.restoreAfterCapture()
        super.onDestroy()
    }

    private fun dp(value: Int) = (value * resources.displayMetrics.density + .5f).toInt()

    private companion object {
        const val REQUEST_CAMERA = 9104
        const val REQUEST_SYSTEM_CAMERA = 9105
        const val SYSTEM_CAMERA_POLL_MS = 400L
        const val SYSTEM_CAMERA_POLL_MAX_ATTEMPTS = 10
        const val PREVIEW_RESOLUTION_POLL_MS = 50L
        const val PREVIEW_RESOLUTION_MAX_ATTEMPTS = 40
        const val SCRIM_COLOR = 0xB3000000.toInt()
    }
}
