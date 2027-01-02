package com.openless.app

import android.content.Context
import android.graphics.Bitmap
import android.graphics.Color
import android.graphics.Outline
import android.graphics.drawable.GradientDrawable
import android.view.Gravity
import android.view.View
import android.view.ViewOutlineProvider
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.TextView
import android.widget.Toast
import androidx.camera.core.AspectRatio
import androidx.camera.core.CameraSelector
import androidx.camera.core.ImageCapture
import androidx.camera.core.ImageCaptureException
import androidx.camera.core.Preview
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.camera.view.PreviewView
import androidx.core.content.ContextCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleOwner
import androidx.lifecycle.LifecycleRegistry
import java.io.File

/**
 * In-IME camera overlay (task cam295 / a278cam): the capture card lives as
 * the topmost child of the IME input window instead of a separate Activity.
 * Opening a translucent Activity stole window focus, the framework unbound
 * the IME session, and direct insert could never land in the original
 * editor (R71 field report). Hosting the card inside the IME window keeps
 * the live InputConnection bound: preview -> OCR -> selection -> polish all
 * run here, and the final insert goes through the service commit ticket
 * while this view is still attached. The view is removed only after the
 * service confirms INSERTED; RETRY keeps the selection for another tap and
 * UNCONFIRMED stays in flight so text is never duplicated.
 *
 * CameraX needs a LifecycleOwner: the registry below is driven by
 * attach/detach, so binding pauses while detached and release() destroys
 * it (no leaked camera). The only Activity this flow ever opens is the
 * translucent camera-permission prompt (task-allowed exception); its
 * result resumes through OpenLessPermissionBridge exactly once.
 */
internal class ImeCameraOcrOverlayView(
    context: Context,
    private val palette: ImePalette = ImePalette.resolve(false),
    private val englishUi: Boolean = false,
    private val onClose: () -> Unit,
    private val onCommit: (String, (ImePhotoCaptureBus.CommitResult) -> Unit) -> Boolean,
) : FrameLayout(context), LifecycleOwner {

    private val lifecycleRegistry = LifecycleRegistry(this)
    override val lifecycle: Lifecycle get() = lifecycleRegistry

    private var permissionRequestInFlight = false
    internal fun permissionRequestInFlightForTest(): Boolean = permissionRequestInFlight
    internal fun isClosedForTest(): Boolean = closed
    internal fun isDestroyedForTest(): Boolean = destroyed
    internal fun lifecycleStateForTest(): Lifecycle.State = lifecycleRegistry.currentState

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
    private var systemOutput: File? = null

    private fun releaseSystemOutput(delete: Boolean = true) {
        val file = systemOutput ?: return
        systemOutput = null
        if (ImePhotoCapture.pendingOutput() == file) ImePhotoCapture.storePendingOutput(null)
        if (delete) file.delete()
    }
    /** The camera app covered this window at least once in the current hand-off. */
    private var leftForSystemCamera = false
    private var capturing = false
    private var recognizing = false
    private var closed = false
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
    /** True once a Commit is staged; release() must not also send Cancelled for the same capture. */
    private var commitStaged = false
    /** True while one Commit attempt is in flight; blocks a second delivery until it resolves. */
    private var commitInFlight = false

    init {
        setBackgroundColor(SCRIM_COLOR)
        clipChildren = false
        clipToPadding = false
        val metrics = resources.displayMetrics
        val portrait = metrics.widthPixels <= metrics.heightPixels
        maxCardWidth = minOf((metrics.widthPixels * .92f).toInt(), dp(520)).coerceAtLeast(1)
        cardPadding = dp(16)
        maxPreviewWidth = (maxCardWidth - 2 * cardPadding).coerceAtLeast(1)
        maxPreviewHeight = overlayPreviewMaxHeight(metrics.heightPixels)
        previewAspect = ImeCameraCardGeometry.defaultDisplayAspect(portrait)
        val initialBox = ImeCameraCardGeometry.fitPreviewBox(maxPreviewWidth, maxPreviewHeight, previewAspect)
        val initialCardWidth = (initialBox.first + 2 * cardPadding).coerceAtMost(maxCardWidth).coerceAtLeast(1)

        val cardRadius = dp(22).toFloat()
        val card = LinearLayout(context).apply {
            orientation = LinearLayout.VERTICAL
            tag = "ime-camera-capture-card"
            background = GradientDrawable().apply {
                cornerRadius = cardRadius
                setColor(palette.surface)
            }
            // Clip content + elevation shadow to the exact rounded outline so
            // the card edge, shadow and full-screen scrim stay flush.
            clipToOutline = true
            outlineProvider = roundedOutline(cardRadius)
            elevation = dp(12).toFloat()
            setPadding(cardPadding, dp(12), cardPadding, dp(12))
        }
        cardView = card
        val header = LinearLayout(context).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
        }
        header.addView(TextView(context).apply {
            text = if (englishUi) "Photo input" else "拍照输入"
            textSize = 17f
            setTextColor(palette.text)
            gravity = Gravity.CENTER_VERTICAL or Gravity.START
        }, LinearLayout.LayoutParams(0, dp(40), 1f))
        header.addView(TextView(context).apply {
            text = "✕"
            textSize = 16f
            gravity = Gravity.CENTER
            contentDescription = "关闭"
            setTextColor(palette.secondaryText)
            isFocusable = true
            tag = "ime-camera-close"
            setOnClickListener { if (!closed) cancel() }
        }, LinearLayout.LayoutParams(dp(40), dp(40)))
        card.addView(header, LinearLayout.LayoutParams(-1, dp(40)))

        hint = TextView(context).apply {
            text = if (englishUi) "Opening camera…" else "正在打开相机…"
            textSize = 13f
            setTextColor(Color.DKGRAY)
            gravity = Gravity.CENTER
            tag = "ime-camera-hint"
        }
        card.addView(hint, LinearLayout.LayoutParams(-1, dp(28)))

        val frameRadius = dp(18).toFloat()
        captureFrame = FrameLayout(context).apply {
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
        previewView = PreviewView(context).apply {
            // FIT_CENTER never crops: with the frame already matching the
            // camera ratio the live picture fills every pixel edge-to-edge.
            scaleType = PreviewView.ScaleType.FIT_CENTER
            implementationMode = PreviewView.ImplementationMode.COMPATIBLE
            tag = "ime-camera-preview"
        }
        captureFrame?.addView(previewView, FrameLayout.LayoutParams(-1, -1))
        shutter = TextView(context).apply {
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
            context,
            palette,
            englishUi = englishUi,
            onRetake = { retakeFromResult() },
            onInsert = { text, polished -> commitSelection(text, polished) },
            onCancel = { cancel() },
            onInsertWithLayout = { text, polished, layout -> onPanelInsert(text, polished, layout) },
        ).apply {
            visibility = View.GONE
        }
        resultPanel = panel
        card.addView(panel, LinearLayout.LayoutParams(-1, -2))

        addView(card, FrameLayout.LayoutParams(initialCardWidth, -2, Gravity.CENTER))

        tag = "ime-camera-capture-overlay"
        warmUpOcrEngine()
        if (ImeCameraPermission.granted(context)) {
            startCamera()
        } else {
            requestCameraPermission()
        }
    }

    internal fun requestCameraPermission() {
        if (closed || destroyed || permissionRequestInFlight) return
        // Camera fix (a278cam): register the one-shot listener BEFORE launching the permission
        // activity: CameraPermissionActivity can resolve synchronously
        // (already-granted fast path / onDestroy) before ensure()
        // returns, which would drop the result and wedge this overlay
        // in "requesting" state forever. Also make denial retryable:
        // previously shutter was hidden with no retry affordance, and
        // showCameraOcrOverlay() early-returns while this overlay
        // exists, so a denied user could never retry without closing.
        permissionRequestInFlight = true
        hint?.text = "正在请求相机权限，允许后会自动打开拍照"
        OpenLessPermissionBridge.setCameraPermissionListener { granted ->
            permissionRequestInFlight = false
            post {
                if (closed || destroyed) return@post
                if (granted) {
                    if (ImeCameraPermission.granted(context)) startCamera()
                    else requestCameraPermission()
                } else {
                    hint?.text = "需要相机权限才能拍照输入"
                    shutter?.visibility = View.VISIBLE
                    shutter?.text = "重试"
                    shutter?.isEnabled = true
                    shutter?.alpha = 1f
                    shutter?.setOnClickListener { requestCameraPermission() }
                }
            }
        }
        if (ImeCameraPermission.ensure(context)) {
            // Already granted: cancel the (not yet needed) listener.
            OpenLessPermissionBridge.setCameraPermissionListener(null)
            permissionRequestInFlight = false
            startCamera()
            return
        }
        if (closed || destroyed) {
            OpenLessPermissionBridge.setCameraPermissionListener(null)
            permissionRequestInFlight = false
        }
    }

    /** CameraX preview; on any failure the system camera app is the fallback. */
    internal fun startCamera() {
        if (closed || destroyed || usingSystemCamera || cameraStarting) return
        if (!ImeCameraPermission.granted(context)) return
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
        val providerFuture = runCatching { ProcessCameraProvider.getInstance(context) }.getOrNull()
        if (providerFuture == null) {
            cameraStarting = false
            startSystemCameraFallback("相机启动失败")
            return
        }
        providerFuture.addListener({
            if (closed || destroyed || usingSystemCamera) {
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
                provider.bindToLifecycle(this@ImeCameraOcrOverlayView, selector, preview, capture)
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
        }, ContextCompat.getMainExecutor(context))
    }

    /**
     * CameraX publishes the bound preview resolution shortly after the
     * surface request completes. Poll briefly (bounded) and resize the card to
     * that exact ratio; a 16:9 buffer and a 4:3 buffer both fit without crop.
     */
    private fun observePreviewAspect(preview: Preview) {
        if (closed || destroyed || usingSystemCamera) return
        val info = preview.resolutionInfo
        if (info != null && info.resolution.width > 0 && info.resolution.height > 0) {
            val aspect = ImeCameraCardGeometry.displayAspect(
                info.resolution.width, info.resolution.height, info.rotationDegrees,
            )
            applyPreviewAspect(aspect)
            return
        }
        if (resolutionPollAttempts++ >= PREVIEW_RESOLUTION_MAX_ATTEMPTS) return
        postDelayed({
            if (!closed && !destroyed && boundPreview === preview) observePreviewAspect(preview)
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
        if (closed || destroyed || usingSystemCamera) return
        usingSystemCamera = true
        leftForSystemCamera = false
        cameraStarting = false
        cameraBound = false
        boundPreview = null
        hint?.visibility = View.VISIBLE
        hint?.text = "$reason，正在打开系统相机…"
        val output = ImePhotoCapture.captureFile(context)
        systemOutput = output
        val intent = ImePhotoCapture.systemCameraIntent(context, output)
        if (intent == null) {
            releaseSystemOutput()
            usingSystemCamera = false
            hint?.text = "$reason，相机不可用，请检查相机权限或设备"
            shutter?.text = "重试"
            shutter?.isEnabled = true
            shutter?.alpha = 1f
            shutter?.visibility = View.VISIBLE
            shutter?.setOnClickListener { resetForRetry() }
            return
        }
        ImePhotoCapture.storePendingOutput(output)
        kotlin.runCatching { context.startActivity(intent) }
            .onFailure {
                // A failed hand-off must not leave the card wedged in system-camera
                // mode with a stale output file; fail() closes through onClose().
                releaseSystemOutput()
                usingSystemCamera = false
                fail("无法打开相机：${it.message ?: "未知错误"}")
            }
        // The card stays attached while the camera app covers it, so the poll
        // has to start here: onAttachedToWindow already ran before this.
        if (usingSystemCamera && !closed && !destroyed) {
            removeCallbacks(systemCameraPoll)
            systemCameraPollAttempts = 0
            postDelayed(systemCameraPoll, SYSTEM_CAMERA_POLL_MS)
        }
    }

    /** Returns to the CameraX preview after a fallback failure, without finishing. */
    internal fun resetForRetry() {
        if (closed || destroyed) return
        usingSystemCamera = false
        leftForSystemCamera = false
        imageCapture = null
        cameraBound = false
        boundPreview = null
        cameraStarting = false
        releaseSystemOutput()
        removeCallbacks(systemCameraPoll)
        systemCameraPollAttempts = 0
        showCaptureStep("正在打开相机…", "拍照")
        startCamera()
    }

    internal fun takePhoto() {
        if (capturing || closed || destroyed || recognizing) return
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
        val output = ImePhotoCapture.captureFile(context)
        val options = ImageCapture.OutputFileOptions.Builder(output).build()
        capture.takePicture(options, ContextCompat.getMainExecutor(context),
            object : ImageCapture.OnImageSavedCallback {
                override fun onImageSaved(result: ImageCapture.OutputFileResults) {
                    capturing = false
                    // Camera fix (a278cam): late camera callback after close/release()/editor
                    // switch must not revive OCR on a detached view.
                    if (closed || destroyed || recognizing) { output.delete(); return }
                    recognizeFile(output)
                }

                override fun onError(exception: ImageCaptureException) {
                    capturing = false
                    output.delete()
                    if (closed || destroyed) return
                    shutter?.isEnabled = true
                    shutter?.alpha = 1f
                    fail("拍照失败：${exception.message ?: "未知错误"}")
                }
            })
    }

    /**
     * While the system camera covers us, poll the pending output file.
     * Activity-result callbacks are dropped by several OEM camera
     * apps when the caller is paused underneath them.
     */
    private val systemCameraPoll = object : Runnable {
        override fun run() {
            if (closed || destroyed || !usingSystemCamera) return
            val output = systemOutput
            if (output != null && output.isFile && output.length() > 0L) {
                recognizeFile(output)
                return
            }
            // Never close on a timer: while the camera app covers us the user
            // may still be framing. A photo-less return is decided by the
            // visibility/focus transition and closes through onClose().
            if (++systemCameraPollAttempts >= SYSTEM_CAMERA_POLL_MAX_ATTEMPTS) return
            postDelayed(this, SYSTEM_CAMERA_POLL_MS)
        }
    }

    override fun onAttachedToWindow() {
        super.onAttachedToWindow()
        if (lifecycleRegistry.currentState == Lifecycle.State.INITIALIZED) {
            lifecycleRegistry.currentState = Lifecycle.State.CREATED
        }
        if (lifecycleRegistry.currentState == Lifecycle.State.CREATED) {
            lifecycleRegistry.currentState = Lifecycle.State.STARTED
        }
        if (lifecycleRegistry.currentState == Lifecycle.State.STARTED) {
            lifecycleRegistry.currentState = Lifecycle.State.RESUMED
        }
        if (usingSystemCamera && !closed) {
            systemCameraPollAttempts = 0
            postDelayed(systemCameraPoll, SYSTEM_CAMERA_POLL_MS)
        } else if (!closed && !cameraBound && !cameraStarting && !recognizing &&
            resultPanel?.visibility != View.VISIBLE && ImeCameraPermission.granted(context)) {
            startCamera()
        }
    }

    /**
     * The camera app covering this window is the only reason the card survives a
     * window hide. Coming back without a photo is a cancelled capture: it closes
     * this card through [onClose] (which removes only this overlay) and never
     * hides the keyboard behind the user.
     */
    override fun onWindowVisibilityChanged(visibility: Int) {
        super.onWindowVisibilityChanged(visibility)
        if (visibility != View.VISIBLE) {
            if (usingSystemCamera) leftForSystemCamera = true
            return
        }
        checkSystemCameraReturn()
    }

    override fun onWindowFocusChanged(hasWindowFocus: Boolean) {
        super.onWindowFocusChanged(hasWindowFocus)
        if (!hasWindowFocus) {
            if (usingSystemCamera) leftForSystemCamera = true
            return
        }
        checkSystemCameraReturn()
    }

    /** Test-visible seam for the photo-less system-camera return. */
    internal fun checkSystemCameraReturn() {
        if (closed || destroyed || !usingSystemCamera || !leftForSystemCamera) return
        val output = systemOutput
        if (output != null && output.isFile && output.length() > 0L) {
            recognizeFile(output)
            return
        }
        cancel()
    }

    override fun onSizeChanged(w: Int, h: Int, oldw: Int, oldh: Int) {
        super.onSizeChanged(w, h, oldw, oldh)
        // Camera fix (a278cam): init-time metrics are stale after rotation / IME window resize:
        // the attached height drives the preview cap (see
        // overlayPreviewMaxHeight). Recompute from the live size and
        // re-fit the card instead of keeping portrait-era bounds.
        if ((w > 0 || h > 0) && !closed && !destroyed) {
            val metrics = resources.displayMetrics
            maxCardWidth = minOf((metrics.widthPixels * .92f).toInt(), dp(520)).coerceAtLeast(1)
            maxPreviewWidth = (maxCardWidth - 2 * cardPadding).coerceAtLeast(1)
            maxPreviewHeight = overlayPreviewMaxHeight(metrics.heightPixels)
            applyPreviewGeometry()
        }
    }

    override fun onDetachedFromWindow() {
        removeCallbacks(systemCameraPoll)
        if (lifecycleRegistry.currentState == Lifecycle.State.RESUMED) {
            lifecycleRegistry.currentState = Lifecycle.State.STARTED
        }
        if (lifecycleRegistry.currentState == Lifecycle.State.STARTED) {
            lifecycleRegistry.currentState = Lifecycle.State.CREATED
        }
        super.onDetachedFromWindow()
    }

    /** Decodes, rotates (EXIF), bounds and OCRs one captured file off the UI thread. */
    internal fun recognizeFile(file: File) {
        if (closed || destroyed || recognizing) return
        recognizing = true
        if (file == systemOutput) releaseSystemOutput(delete = false)
        usingSystemCamera = false
        cameraStarting = false
        cameraBound = false
        boundPreview = null
        removeCallbacks(systemCameraPoll)
        hint?.text = "识别中…"
        shutter?.visibility = View.GONE
        Thread {
            val bitmap = ImePhotoImages.loadBound(file.absolutePath)
            if (bitmap == null) {
                post {
                    recognizing = false
                    if (closed || destroyed) return@post
                    showCaptureError("照片读取失败，请重拍")
                }
                return@Thread
            }
            val engine = obtainOcrEngine()
            val readiness = runCatching { engine.readiness() }.getOrElse {
                ImeOcrReadiness.Unavailable("识别引擎不可用：${it.message ?: it.javaClass.simpleName}")
            }
            if (!readiness.ready) {
                bitmap.recycle()
                post {
                    recognizing = false
                    if (closed || destroyed) return@post
                    showCaptureError(readinessMessage(readiness))
                }
                return@Thread
            }
            engine.recognize(bitmap) { result ->
                result.onSuccess { blocks ->
                    post {
                        recognizing = false
                        if (closed) { bitmap.recycle(); return@post }
                        showResult(bitmap, blocks)
                    }
                }.onFailure { error ->
                    bitmap.recycle()
                    post {
                        recognizing = false
                        if (closed || destroyed) return@post
                        showCaptureError(error.message ?: "识别失败，请重拍")
                    }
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
        if (closed || destroyed) { bitmap.recycle(); return }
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
        if (closed || destroyed) return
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
        if (closed) return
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
        releaseSystemOutput()
        removeCallbacks(systemCameraPoll)
        systemCameraPollAttempts = 0
        showCaptureStep("正在打开相机…", "拍照")
        startCamera()
    }

    /** The result panel's 「直接上屏」/「润色」 action. */
    internal fun commitSelection(text: String, polished: Boolean, layout: ImeOcrLayout = ImeOcrLayout.Empty) {
        if (closed) return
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
        if (closed) return
        if (!polished) {
            deliverCommit(text, layout)
            return
        }
        val panel = resultPanel ?: return
        val generation = resultGeneration
        panel.setBusy(true, polishing = true)
        polishRequest = ImeOcrPolish.polishOutcome(text, layout, context) { outcome ->
            post {
                if (closed || generation != resultGeneration || resultPanel !== panel) return@post
                polishRequest = null
                panel.setBusy(false)
                when (outcome) {
                    is ImeOcrPolishOutcome.Success -> {
                        val polishedText = outcome.text.trim()
                        if (polishedText.isEmpty()) {
                            Toast.makeText(context, ImeOcrPolish.failureMessage(ImeOcrPolishFailure.NO_RESULT), Toast.LENGTH_LONG).show()
                        } else {
                            deliverCommit(polishedText, layout)
                        }
                    }
                    is ImeOcrPolishOutcome.Failed ->
                        Toast.makeText(context, ImeOcrPolish.failureMessage(outcome.reason), Toast.LENGTH_LONG).show()
                }
            }
        }
    }

    private fun deliverCommit(text: String, layout: ImeOcrLayout) {
        val panel = resultPanel ?: return
        if (closed || commitInFlight || commitStaged) return
        panel.setBusy(true)
        commitInFlight = true
        // The overlay lives inside the IME window, so the editor ticket
        // can COMMIT synchronously while we stay attached. onCommit returns
        // false only when the service refused the ticket outright (no
        // pending state held); then the card must stay open with its
        // selection. A completion may also fire synchronously inside
        // onCommit (same call stack): capture it and apply it only after
        // onCommit returns, so a synchronous RETRY/UNCONFIRMED keeps the
        // card open rather than racing the stage/remove decision. Only a
        // confirmed INSERTED (or accepted staging) removes this view.
        var inDeliver = true
        var syncResult: ImePhotoCaptureBus.CommitResult? = null
        val delivered = onCommit(text) { result -> run {
                if (inDeliver) {
                    if (syncResult == null) syncResult = result
                    return@run
                }
                if (resultPanel !== panel) return@run
                if (commitStaged) {
                    if (result == ImePhotoCaptureBus.CommitResult.INSERTED) {
                        ImePhotoCapture.onOutcomeConsumed()
                        closeView()
                    }
                    return@run
                }
                when (result) {
                    ImePhotoCaptureBus.CommitResult.INSERTED -> {
                        commitStaged = true
                        commitInFlight = false
                        ImePhotoCapture.onOutcomeConsumed()
                        closeView()
                    }
                    ImePhotoCaptureBus.CommitResult.RETRY -> {
                        commitInFlight = false
                        panel.setBusy(false)
                        Toast.makeText(context, "输入位置暂不可用，识别结果已保留，可重试", Toast.LENGTH_LONG).show()
                    }
                    ImePhotoCaptureBus.CommitResult.UNCONFIRMED -> {
                        panel.setBusy(true)
                        Toast.makeText(context, "上屏结果无法确认，已保留识别内容且不会重复提交", Toast.LENGTH_LONG).show()
                    }
                }
            } }
        inDeliver = false
        if (!delivered) {
            commitInFlight = false
            panel.setBusy(false)
            Toast.makeText(context, "输入法暂不可用，识别结果已保留，可重试", Toast.LENGTH_LONG).show()
            return
        }
        when (syncResult) {
            null -> {
                // Accepted by the service, completion still pending (async
                // INSERTED/RETRY/UNCONFIRMED): stay mounted and busy until
                // the service confirms. Closing only on INSERTED keeps the
                // selection retryable if the pending commit later RETRYs,
                // and commitInFlight blocks any duplicate submit meanwhile.
                panel.setBusy(true)
            }
            ImePhotoCaptureBus.CommitResult.INSERTED -> {
                commitStaged = true
                commitInFlight = false
                ImePhotoCapture.onOutcomeConsumed()
                closeView()
            }
            ImePhotoCaptureBus.CommitResult.RETRY -> {
                // Synchronous failure: service holds nothing (pending was
                // refused/cleared), so keep the card open with the selection
                // for a user retry instead of closing and losing the text.
                commitInFlight = false
                panel.setBusy(false)
                Toast.makeText(context, "输入位置暂不可用，识别结果已保留，可重试", Toast.LENGTH_LONG).show()
            }
            ImePhotoCaptureBus.CommitResult.UNCONFIRMED -> {
                panel.setBusy(true)
                Toast.makeText(context, "上屏结果无法确认，已保留识别内容且不会重复提交", Toast.LENGTH_LONG).show()
            }
        }
    }

    /** Loads the OCR engine on a worker thread while the preview opens. */
    private fun warmUpOcrEngine() {
        synchronized(ocrEngineLock) {
            if (ocrWarmStarted || closed || destroyed) return
            ocrWarmStarted = true
        }
        Thread {
            val engine = runCatching { ImeOcrEngineFactory.create(context.applicationContext) }.getOrNull()
            val accepted = synchronized(ocrEngineLock) {
                if (destroyed || closed || engine == null) false else {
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
    private fun obtainOcrEngine(): ImeOcrEngine {
        ocrEngine?.let { return it }
        if (ocrWarmStarted) {
            runCatching { ocrEngineReady.get(2, java.util.concurrent.TimeUnit.SECONDS) }
            ocrEngine?.let { return it }
        }
        synchronized(ocrEngineLock) {
            ocrEngine?.let { return it }
            if (!ocrWarmStarted) ocrWarmStarted = true
            val engine = ImeOcrEngineFactory.create(context.applicationContext)
            if (!destroyed && !closed) {
                ocrEngine = engine
                ocrEngineReady.complete(engine)
            }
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
        if (closed) return
        // Deliberately not setting closed here: fail()/cancel() call
        // closeView() next, which owns the terminal flag + host removal.
        invalidatePolishResult()
        ImePhotoCapture.onOutcomeConsumed()
        ImePhotoCaptureBus.deliver(outcome)
    }

    internal fun fail(message: String) {
        if (closed) return
        removeCallbacks(systemCameraPoll)
        releaseSystemOutput()
        deliver(ImePhotoCaptureBus.Outcome.Failed(message))
        Toast.makeText(context, message, Toast.LENGTH_LONG).show()
        closeView()
    }

    internal fun cancel() {
        if (closed) return
        invalidatePolishResult()
        // A cancelled hand-off must not leave its output file for the next card.
        removeCallbacks(systemCameraPoll)
        releaseSystemOutput()
        deliver(ImePhotoCaptureBus.Outcome.Cancelled)
        closeView()
    }

    private fun invalidatePolishResult() {
        resultGeneration++
        polishRequest?.cancel()
        polishRequest = null
        resultPanel?.setBusy(false)
    }

    private fun closeView() {
        if (closed) return
        closed = true
        onClose()
    }

    private fun roundedOutline(radius: Float) = object : ViewOutlineProvider() {
        override fun getOutline(view: View, outline: Outline) {
            if (view.width <= 0 || view.height <= 0) outline.setEmpty()
            else outline.setRoundRect(0, 0, view.width, view.height, radius)
        }
    }

    internal fun release() {
        if (destroyed) return
        destroyed = true
        releaseSystemOutput()
        closed = true
        invalidatePolishResult()
        removeCallbacks(systemCameraPoll)
        boundPreview = null
        resultPanel?.clear()
        resultBitmap?.recycle()
        resultBitmap = null
        runCatching { cameraProvider?.unbindAll() }
        cameraProvider = null
        imageCapture = null
        cameraBound = false
        cameraStarting = false
        permissionRequestInFlight = false
        OpenLessPermissionBridge.setCameraPermissionListener(null)
        synchronized(ocrEngineLock) {
            val engine = ocrEngine
            ocrEngine = null
            runCatching { engine?.close() }
        }
        if (!ocrEngineReady.isDone) ocrEngineReady.complete(null)
        lifecycleRegistry.currentState = Lifecycle.State.DESTROYED
    }

    /** Preview height cap: IME window is shorter than the screen, so cap by
     *  the attached height when known, else 45% of the screen (never the
     *  Activity-era 62% which would clip inside the keyboard window). */
    internal fun overlayPreviewMaxHeight(screenHeightPx: Int): Int {
        val attached = height.takeIf { it > 0 } ?: width.takeIf { it > 0 }
        val cap = attached ?: (screenHeightPx * .45f).toInt()
        return cap.coerceAtLeast(dp(160))
    }

    private fun dp(value: Int) = (value * resources.displayMetrics.density + .5f).toInt()

    private companion object {
        const val SYSTEM_CAMERA_POLL_MS = 400L
        const val SYSTEM_CAMERA_POLL_MAX_ATTEMPTS = 10
        const val PREVIEW_RESOLUTION_POLL_MS = 50L
        const val PREVIEW_RESOLUTION_MAX_ATTEMPTS = 40
        const val SCRIM_COLOR = 0xB3000000.toInt()
    }
}
