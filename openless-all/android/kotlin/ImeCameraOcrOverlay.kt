package com.openless.app

import android.content.Context
import android.content.res.ColorStateList
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Path
import android.graphics.drawable.GradientDrawable
import android.graphics.drawable.RippleDrawable
import android.view.Gravity
import android.view.TextureView
import android.view.View
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.TextView

/**
 * Legacy popup OCR card kept as a keyboard-side host seam. The production
 * photo flow now lives entirely in the translucent [ImeCameraCaptureActivity]
 * (camera preview -> original photo with bounding boxes -> drag/tap selection
 * -> insert), so this overlay uses the same [ImeOcrResultPanel] when a host
 * needs the in-keyboard variant (for example a fake camera in tests).
 */
internal class ImeCameraOcrOverlay(
    context: Context,
    private val palette: ImePalette,
    private val engine: ImeOcrEngine,
    private val captureFactory: () -> ImeCameraPreview?,
    private val englishUi: Boolean,
    private val insert: (String) -> Boolean,
    private val polish: (String, (String?) -> Unit) -> Unit,
    private val notice: (String) -> Unit = {},
    private val requestPermission: () -> Boolean = { true },
    private val requestClose: () -> Unit = {},
    private val onTakePhoto: () -> Unit = {},
    private val onPolishWithContext: ((String, ImeOcrLayout, (String?) -> Unit) -> Unit)? = null,
    private val onPolishOutcome: ((String, ImeOcrLayout, (ImeOcrPolishOutcome) -> Unit) -> Unit)? = null,
) : FrameLayout(context) {

    private enum class Step { PREVIEW, BUSY, RESULT, BLOCKED }

    private val card = LinearLayout(context)
    private val previewView = TextureView(context)
    private val captureFrame = FrameLayout(context)
    private val captureHint = label("")
    private val shutter = button("拍照", "ime-ocr-shutter") { capture() }
    private val messageView = label("").apply {
        tag = "ime-ocr-message"
        textSize = 13f
        gravity = Gravity.START
        setTextColor(palette.secondaryText)
        visibility = GONE
    }
    private val retry: TextView = button("重试检测", "ime-ocr-retry") { begin() }.apply { tag = "ime-ocr-retry"; visibility = GONE }
    private val resultPanel = ImeOcrResultPanel(
        context, palette, englishUi,
        onRetake = { retake() },
        onInsert = { text, polished -> insertSelected(text, polished) },
        onNotice = notice,
        onInsertWithLayout = { text, polished, layout -> insertSelected(text, polished, layout) },
    ).apply { visibility = GONE }

    private var step = Step.PREVIEW
    private var capturedBitmap: Bitmap? = null
    private var camera: ImeCameraPreview? = null
    private var cameraStarted = false
    private var busy = false
    /** True from shutter tap (production handoff) until the bus outcome lands. */
    private var captureInFlight = false
    /** A release() arrived while captureInFlight; run it once the outcome lands. */
    private var releasePending = false
    internal fun isCaptureInFlight(): Boolean = captureInFlight

    init {
        setBackgroundColor(0xB3000000.toInt())
        clipChildren = false
        card.orientation = LinearLayout.VERTICAL
        card.background = GradientDrawable().apply {
            cornerRadius = dp(22).toFloat()
            setColor(palette.surface)
        }
        card.setPadding(dp(16), dp(12), dp(16), dp(12))
        card.tag = "ime-ocr-card"

        val header = LinearLayout(context).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
        }
        header.addView(label(ui("拍照输入", "Photo input")).apply {
            textSize = 17f
            setTextColor(palette.text)
            gravity = Gravity.START
        }, LinearLayout.LayoutParams(0, dp(40), 1f))
        header.addView(label("✕").apply {
            tag = "ime-ocr-close"
            textSize = 16f
            gravity = Gravity.CENTER
            isFocusable = true
            contentDescription = ui("关闭", "Close")
            setTextColor(palette.secondaryText)
            setOnClickListener { if (!busy) requestClose() }
        }, LinearLayout.LayoutParams(dp(40), dp(40)))
        card.addView(header, LinearLayout.LayoutParams(-1, dp(40)))

        val messageRow = LinearLayout(context).apply { orientation = LinearLayout.VERTICAL }
        messageRow.addView(messageView, LayoutParams(-1, -2))
        messageRow.addView(retry, LayoutParams(-2, dp(36)))
        card.addView(messageRow, LayoutParams(-1, -2))

        // Rounded four-corner capture frame over the live preview.
        captureFrame.background = GradientDrawable().apply {
            cornerRadius = dp(18).toFloat()
            setColor(0xFF000000.toInt())
        }
        captureFrame.clipToOutline = true
        captureFrame.addView(previewView, LayoutParams(-1, -1))
        captureFrame.addView(CornerFrame(context, palette), LayoutParams(-1, -1))
        captureHint.apply {
            textSize = 13f
            setTextColor(0xCCFFFFFF.toInt())
            gravity = Gravity.CENTER
            tag = "ime-ocr-hint"
        }
        captureFrame.addView(captureHint, LayoutParams(-1, -1))
        shutter.apply {
            textSize = 15f
            setTextColor(0xFFFFFFFF.toInt())
            background = RippleDrawable(ColorStateList.valueOf(palette.pressed), GradientDrawable().apply {
                shape = GradientDrawable.OVAL
                setColor(palette.accent)
            }, null)
        }
        captureFrame.addView(shutter, LayoutParams(dp(64), dp(64), Gravity.BOTTOM or Gravity.CENTER_HORIZONTAL).apply {
            bottomMargin = dp(12)
        })
        card.addView(captureFrame, LayoutParams(-1, dp(220)).apply { topMargin = dp(6) })
        card.addView(resultPanel, LayoutParams(-1, -2))
        addView(card, LayoutParams(-1, -2, Gravity.CENTER).apply {
            leftMargin = dp(16); rightMargin = dp(16)
        })
        previewView.tag = "ime-ocr-preview"
        setTag("ime-ocr-overlay")
        setStep(Step.PREVIEW)
    }

    /** Called once the overlay is attached and has a valid window token. */
    fun begin() {
        if (busy) return
        // When a host keeps this overlay alive across photos, warm the
        // recognizer once so the first capture does not pay cold start.
        runCatching { engine.warmUp() }
        showMessage(null)
        resultPanel.clear()
        releaseCaptured()
        // OCR readiness used to gate the whole feature here: with no bundled
        // weights the overlay blocked on "缺少 manifest.json" before the camera
        // ever opened, which read as "拍照输入完全无法使用". Readiness is now
        // checked inside the capture activity after the photo exists; the
        // overlay only needs the camera permission to launch capture.
        if (!requestPermission()) {
            // Permission was just requested via the translucent activity;
            // stay resumable instead of wedging on a blocked step.
            block(ui("正在请求相机权限，允许后会自动重新打开拍照", "Requesting camera permission. Photo input reopens automatically once allowed."))
            return
        }
        busy = false
        resultPanel.setBusy(false)
        setStep(Step.PREVIEW)
        captureHint.text = ui("点拍照，打开相机拍下要识别的文字", "Tap shutter to open the camera and photograph the text")
        captureHint.visibility = VISIBLE
        previewView.visibility = VISIBLE
        shutter.visibility = VISIBLE
        shutter.text = ui("拍照", "Photo")
    }

    /** Resumes after the translucent permission activity granted CAMERA. */
    internal fun onCameraPermissionGranted() {
        if (busy) return
        showMessage(null)
        retry.visibility = GONE
        setStep(Step.PREVIEW)
        captureHint.text = ui("点拍照，打开相机拍下要识别的文字", "Tap shutter to open the camera and photograph the text")
        captureHint.visibility = VISIBLE
        shutter.visibility = VISIBLE
        shutter.text = ui("拍照", "Photo")
    }

    /** Entry point used by the host's permission-resume callback. */
    internal fun resumeAfterPermission(granted: Boolean) {
        if (granted) onCameraPermissionGranted() else begin()
    }

    /**
     * Capture entry point. In production the shutter hands off to the
     * dedicated foreground capture activity; tests inject a fake
     * [ImeCameraPreview] via [captureFactory].
     */
    internal fun capture() {
        if (busy || step == Step.RESULT || captureInFlight) return
        val preview = camera ?: captureFactoryOrNull()
        if (preview != null) {
            // In-process preview/fake path completes via recognize(); only the
            // production activity handoff needs the bus in-flight guard.
            camera = preview
            cameraStarted = true
            busy = true
            setStep(Step.BUSY)
            captureHint.text = ui("识别中…", "Recognising…")
            captureHint.visibility = VISIBLE
            preview.capture({ bitmap -> recognize(bitmap) }, { error ->
                busy = false
                setStep(Step.PREVIEW)
                block(error)
            })
            return
        }
        captureInFlight = true
        busy = true
        setStep(Step.BUSY)
        captureHint.text = ui("正在打开相机…", "Opening camera…")
        captureHint.visibility = VISIBLE
        runCatching { onTakePhoto() }.onFailure {
            captureInFlight = false
            busy = false
            setStep(Step.PREVIEW)
            block(ui("无法打开相机，请检查相机权限或设备", "Cannot open the camera; check permission or hardware"))
        }
    }

    private fun captureFactoryOrNull(): ImeCameraPreview? =
        runCatching { captureFactory() }.getOrNull()

    /** Result delivered by the capture activity via [ImePhotoCaptureBus]. */
    internal fun onCaptureOutcome(outcome: ImePhotoCaptureBus.Outcome) {
        captureInFlight = false
        when (outcome) {
            is ImePhotoCaptureBus.Outcome.Recognized -> {
                busy = false
                resultPanel.clear()
                releaseCaptured()
                capturedBitmap = outcome.bitmap
                if (outcome.blocks.isEmpty()) {
                    setStep(Step.PREVIEW)
                    shutter.visibility = VISIBLE
                    shutter.text = ui("重拍", "Retake")
                    showMessage(ui("未识别到文字，请调整角度后重拍", "No text found. Adjust the angle and retake."))
                } else {
                    showBlocks(outcome.blocks)
                }
            }
            is ImePhotoCaptureBus.Outcome.Commit -> {
                busy = false
                if (insert(outcome.text)) {
                    resultPanel.currentSelection?.selectAll(false)
                    resultPanel.selector.invalidate()
                    resultPanel.refresh()
                    requestClose()
                } else {
                    notice(ui("输入位置已变化，未上屏", "Insertion point changed; nothing inserted"))
                }
            }
            ImePhotoCaptureBus.Outcome.Cancelled -> {
                busy = false
                resultPanel.clear()
                releaseCaptured()
                setStep(Step.PREVIEW)
                shutter.visibility = VISIBLE
                shutter.text = ui("拍照", "Photo")
            }
            is ImePhotoCaptureBus.Outcome.Failed -> {
                busy = false
                setStep(Step.PREVIEW)
                shutter.visibility = VISIBLE
                shutter.text = ui("重拍", "Retake")
                showMessage(outcome.message)
            }
        }
        if (releasePending) release()
    }

    private fun recognize(bitmap: Bitmap) {
        resultPanel.clear()
        releaseCaptured()
        capturedBitmap = bitmap
        runCatching {
            engine.recognize(bitmap) { result ->
                post {
                    busy = false
                    result.onSuccess { showBlocks(it) }.onFailure { error ->
                        resultPanel.clear()
                        releaseCaptured()
                        setStep(Step.PREVIEW)
                        shutter.visibility = VISIBLE
                        shutter.text = ui("重拍", "Retake")
                        showMessage(error.message ?: ui("识别失败，请重拍", "Recognition failed; retake"))
                    }
                }
            }
        }.onFailure {
            busy = false
            resultPanel.clear()
            releaseCaptured()
            setStep(Step.PREVIEW)
            showMessage(it.message ?: ui("识别失败，请重拍", "Recognition failed; retake"))
        }
    }

    private fun block(message: String) {
        setStep(Step.BLOCKED)
        captureHint.visibility = GONE
        shutter.visibility = GONE
        retry.visibility = VISIBLE
        showMessage(message)
    }

    private fun showMessage(message: String?) {
        messageView.text = message.orEmpty()
        messageView.visibility = if (message.isNullOrBlank()) GONE else VISIBLE
    }

    private fun setStep(value: Step) {
        step = value
        val previewing = value == Step.PREVIEW
        val result = value == Step.RESULT
        captureFrame.visibility = if (result) GONE else VISIBLE
        previewView.visibility = if (previewing || value == Step.BUSY) VISIBLE else INVISIBLE
        shutter.visibility = if (previewing) VISIBLE else GONE
        if (value != Step.BLOCKED) retry.visibility = GONE
        resultPanel.visibility = if (result) VISIBLE else GONE
    }

    private fun retake() {
        if (busy) return
        resultPanel.clear()
        releaseCaptured()
        begin()
    }

    private fun insertSelected(
        text: String,
        polished: Boolean,
        layout: ImeOcrLayout = ImeOcrLayout.Empty,
    ) {
        if (busy) return
        if (!polished) {
            finish(text)
            return
        }
        busy = true
        resultPanel.setBusy(true, polishing = true)
        val done: (String?) -> Unit = { result: String? ->
            post {
                busy = false
                resultPanel.setBusy(false)
                val value = result?.trim().orEmpty()
                if (value.isEmpty()) notice(ui("润色失败，已保留识别结果", "Polish failed; recognised text kept"))
                else finish(value)
            }
        }
        val contextPolish = onPolishWithContext
        val outcomePolish = onPolishOutcome
        runCatching {
            if (outcomePolish != null) {
                outcomePolish(text, layout) { outcome ->
                    post {
                        busy = false
                        resultPanel.setBusy(false)
                        when (outcome) {
                            is ImeOcrPolishOutcome.Success -> {
                                val value = outcome.text.trim()
                                if (value.isEmpty()) notice(ImeOcrPolish.failureMessage(ImeOcrPolishFailure.NO_RESULT, englishUi))
                                else finish(value)
                            }
                            is ImeOcrPolishOutcome.Failed ->
                                notice(ImeOcrPolish.failureMessage(outcome.reason, englishUi))
                        }
                    }
                }
            } else if (contextPolish != null) contextPolish(text, layout, done)
            else polish(ImeOcrPolish.buildPrompt(text, layout), done)
        }.onFailure {
            busy = false
            resultPanel.setBusy(false)
            notice(ui("润色失败，已保留识别结果，可直接上屏或重试", "Polish failed; recognised text kept — insert it directly or retry"))
        }
    }

    private fun finish(text: String) {
        if (insert(text)) {
            resultPanel.currentSelection?.selectAll(false)
            resultPanel.selector.invalidate()
            resultPanel.refresh()
            requestClose()
        } else {
            notice(ui("输入位置已变化，未上屏", "Insertion point changed; nothing inserted"))
        }
    }

    /** OCR finished: shows the original photo with bounding boxes. */
    internal fun showBlocks(blocks: List<ImeOcrBlock>) {
        val ordered = ImeOcrBlock.ordered(blocks)
        if (ordered.isEmpty()) {
            setStep(Step.PREVIEW)
            showMessage(ui("未识别到文字，请调整角度后重拍", "No text found. Adjust the angle and retake."))
            return
        }
        val bitmap = capturedBitmap ?: Bitmap.createBitmap(100, 100, Bitmap.Config.ARGB_8888).also {
            capturedBitmap = it
        }
        resultPanel.show(bitmap, ordered)
        showMessage(null)
        setStep(Step.RESULT)
    }

    /**
     * Called by the host when the popup goes away. While a capture is in
     * flight this must NOT recycle the bitmap/engine: the shutter tap
     * launched a foreground activity, and a popup focus-loss dismiss in
     * that window used to release the overlay out from under the pending
     * bus outcome.
     */
    fun release() {
        if (captureInFlight) {
            releasePending = true
            return
        }
        releasePending = false
        camera?.release()
        camera = null
        cameraStarted = false
        resultPanel.clear()
        releaseCaptured()
        runCatching { engine.close() }
    }

    private fun releaseCaptured() {
        capturedBitmap?.recycle()
        capturedBitmap = null
    }

    override fun onDetachedFromWindow() {
        release()
        super.onDetachedFromWindow()
    }

    private fun label(value: String) = TextView(context).apply {
        text = value
        textSize = 15f
        setTextColor(palette.text)
        gravity = Gravity.CENTER
    }

    private fun button(value: String, id: String, action: () -> Unit) = label(value).apply {
        tag = id
        isFocusable = true
        textSize = 14f
        includeFontPadding = false
        background = RippleDrawable(ColorStateList.valueOf(palette.pressed), GradientDrawable().apply {
            cornerRadius = dp(12).toFloat()
            setColor(palette.key)
        }, null)
        setOnClickListener { if (!busy) action() }
    }

    private fun ui(zh: String, en: String) = if (englishUi) en else zh
    private fun dp(value: Int) = (value * resources.displayMetrics.density + .5f).toInt()
}

/** Four rounded L-shaped corners marking the capture area. */
private class CornerFrame(context: Context, private val palette: ImePalette) : View(context) {
    private val paint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        style = Paint.Style.STROKE
        strokeCap = Paint.Cap.ROUND
        color = palette.accent
    }
    private val path = Path()

    override fun onDraw(canvas: Canvas) {
        val density = resources.displayMetrics.density
        val inset = 12f * density
        val length = 26f * density
        val radius = 14f * density
        paint.strokeWidth = 3f * density
        val left = inset
        val top = inset
        val right = width - inset
        val bottom = height - inset
        if (right <= left || bottom <= top) return
        path.reset()
        // top-left
        path.moveTo(left, top + length)
        path.lineTo(left, top + radius)
        path.quadTo(left, top, left + radius, top)
        path.lineTo(left + length, top)
        // top-right
        path.moveTo(right - length, top)
        path.lineTo(right - radius, top)
        path.quadTo(right, top, right, top + radius)
        path.lineTo(right, top + length)
        // bottom-right
        path.moveTo(right, bottom - length)
        path.lineTo(right, bottom - radius)
        path.quadTo(right, bottom, right - radius, bottom)
        path.lineTo(right - length, bottom)
        // bottom-left
        path.moveTo(left + length, bottom)
        path.lineTo(left + radius, bottom)
        path.quadTo(left, bottom, left, bottom - radius)
        path.lineTo(left, bottom - length)
        canvas.drawPath(path, paint)
    }
}

/** Rounded card container for the OCR overlay, used by the popup host. */
internal object ImeCameraOcrHost {
    /**
     * Shows [overlay] in a keyboard-anchored popup. Returns a dismissal handle;
     * failures (no window token yet) leave the keyboard untouched.
     *
     * The popup is deliberately NOT focusable (`focusable = false`): a
     * focusable popup grabs window focus, and the IME window losing focus
     * would dismiss itself and drop the pending bus outcome.
     */
    fun show(anchor: View, overlay: ImeCameraOcrOverlay): android.widget.PopupWindow? {
        val context = anchor.context
        val metrics = context.resources.displayMetrics
        val width = minOf((metrics.widthPixels * .92f).toInt(), (520 * metrics.density).toInt()).coerceAtLeast(1)
        val height = minOf((metrics.heightPixels * .72f).toInt(), (620 * metrics.density).toInt()).coerceAtLeast(1)
        return runCatching {
            android.widget.PopupWindow(overlay, width, height, false).apply {
                isOutsideTouchable = true
                elevation = 12 * metrics.density
                setOnDismissListener { if (!overlay.isCaptureInFlight()) overlay.release() }
                showAtLocation(anchor, Gravity.CENTER, 0, 0)
            }
        }.getOrNull()
    }
}
