package com.openless.app

import android.animation.ValueAnimator
import android.content.Context
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Path
import android.graphics.RectF
import android.os.Build
import android.view.MotionEvent
import android.view.View
import android.view.ViewConfiguration
import kotlin.math.abs
import kotlin.math.min

/** Reusable microphone gestures; the standalone voice page has been removed. */
internal enum class ImeVoiceGesture { TAP, RAW, QUICK_NOTE, CLOUD_NOTE, REVIEW_CLOUD, CANCEL }

internal class ImeVoiceButton(
    context: Context,
    private val palette: ImePalette,
    private val onGesture: (ImeVoiceGesture) -> Unit,
) : View(context) {
    var isRecording: Boolean = false
        set(value) {
            if (field == value) return
            field = value
            if (!value) {
                samples.fill(0f)
                sampleCount = 0
            }
            pressedState = false
            invalidate()
        }

    var isProcessing: Boolean = false
        set(value) {
            if (field == value) return
            field = value
            invalidate()
        }

    var rawModeActive: Boolean = false
        set(value) {
            if (field == value) return
            field = value
            invalidate()
        }

    var quickNoteActive: Boolean = false
        set(value) {
            if (field == value) return
            field = value
            invalidate()
        }

    var cloudNoteActive: Boolean = false
        set(value) {
            if (field == value) return
            field = value
            invalidate()
        }

    /** 由宿主按真实采集电平写入（0..1）；写入即进入环形历史，无写入则保持静止。 */
    var audioLevel: Float = 0f
        set(value) {
            val level = if (value.isFinite()) value.coerceIn(0f, 1f) else 0f
            field = level
            if (isRecording) pushSample(level)
            invalidate()
        }

    private val samples = FloatArray(SAMPLE_COUNT)
    private var sampleCount = 0
    private var pressedState = false
    private var processingPhase = 0

    private var downX = 0f
    private var downY = 0f
    private var pointerId = -1
    private var tracking = false
    private var gestureCommitted = false

    private val fillPaint = Paint(Paint.ANTI_ALIAS_FLAG)
    private val strokePaint = Paint(Paint.ANTI_ALIAS_FLAG).apply { style = Paint.Style.STROKE }
    private val glyphPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply { style = Paint.Style.FILL }
    private val glyphStroke = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        style = Paint.Style.STROKE
        strokeCap = Paint.Cap.ROUND
    }

    init {
        setWillNotDraw(false)
        isClickable = true
        isFocusable = true
        contentDescription = "语音输入 / Voice input"
    }

    private fun pushSample(value: Float) {
        samples.copyInto(samples, 0, 1)
        samples[samples.lastIndex] = value
        if (sampleCount < SAMPLE_COUNT) sampleCount++
    }

    override fun onTouchEvent(event: MotionEvent): Boolean {
        if (!isEnabled) { clearGesture(); return true }
        if (event.pointerCount != 1) {
            clearGesture()
            return true
        }
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                clearGesture()
                downX = event.x
                downY = event.y
                pointerId = event.getPointerId(0)
                tracking = true
                pressedState = true
                invalidate()
                return true
            }

            MotionEvent.ACTION_MOVE -> return tracking

            MotionEvent.ACTION_UP -> {
                if (!tracking || event.getPointerId(0) != pointerId) {
                    clearGesture()
                    return true
                }
                val gesture = resolveGesture(event.x - downX, event.y - downY)
                clearGesture()
                if (gesture != null && !gestureCommitted) {
                    gestureCommitted = true
                    if (gesture == ImeVoiceGesture.TAP) performClick() else onGesture(gesture)
                }
                return true
            }

            MotionEvent.ACTION_CANCEL -> {
                clearGesture()
                return true
            }
        }
        return super.onTouchEvent(event)
    }

    override fun performClick(): Boolean {
        if (!isEnabled) return false
        super.performClick()
        onGesture(ImeVoiceGesture.TAP)
        return true
    }

    private fun resolveGesture(dx: Float, dy: Float): ImeVoiceGesture? {
        val threshold = maxOf(ViewConfiguration.get(context).scaledTouchSlop.toFloat(), dp(28).toFloat())
        val horizontal = abs(dx)
        val vertical = abs(dy)
        return when {
            horizontal < threshold && vertical < threshold -> ImeVoiceGesture.TAP
            vertical >= horizontal && dy < 0f -> if (isRecording && cloudNoteActive) ImeVoiceGesture.REVIEW_CLOUD else ImeVoiceGesture.RAW
            vertical >= horizontal && dy > 0f -> if (isRecording) ImeVoiceGesture.CANCEL else null
            dx < 0f -> ImeVoiceGesture.QUICK_NOTE
            else -> ImeVoiceGesture.CLOUD_NOTE
        }
    }

    private fun clearGesture() {
        tracking = false
        gestureCommitted = false
        pointerId = -1
        pressedState = false
        invalidate()
    }

    override fun onDetachedFromWindow() {
        clearGesture()
        super.onDetachedFromWindow()
    }

    override fun onDraw(canvas: Canvas) {
        super.onDraw(canvas)
        val cx = width / 2f
        val cy = height / 2f
        val radius = min(width, height) / 2f - dp(5)
        if (radius <= 0f) return

        fillPaint.color = if (pressedState) palette.pressed else palette.key
        canvas.drawCircle(cx, cy, radius, fillPaint)

        strokePaint.color = ringColor()
        strokePaint.strokeWidth = dp(3).toFloat()
        canvas.drawCircle(cx, cy, radius - dp(2), strokePaint)

        when {
            isProcessing -> drawProcessing(canvas, cx, cy, radius)
            isRecording || sampleCount > 0 -> drawWaveform(canvas, cx, cy, radius)
            else -> drawMicrophone(canvas, cx, cy, radius)
        }
    }

    private fun ringColor(): Int = when {
        cloudNoteActive -> palette.error
        rawModeActive || quickNoteActive || isRecording -> palette.accent
        else -> palette.separator
    }

    /** Rounded microphone glyph: pill capsule, U cradle and stem, all Path-based. */
    private fun drawMicrophone(canvas: Canvas, cx: Float, cy: Float, radius: Float) {
        // Glyph extent spans -0.45s..+0.45s vertically, so it stays optically centered.
        val s = radius * 0.92f
        glyphPaint.color = palette.text
        glyphStroke.color = palette.text
        glyphStroke.strokeWidth = s * 0.095f
        glyphStroke.strokeCap = Paint.Cap.ROUND
        glyphStroke.strokeJoin = Paint.Join.ROUND

        // Capsule: a perfect pill built from a rounded-rect Path (radius == half width).
        val halfWidth = s * 0.155f
        val capsule = Path().apply {
            addRoundRect(
                RectF(cx - halfWidth, cy - s * 0.45f, cx + halfWidth, cy + s * 0.09f),
                halfWidth, halfWidth, Path.Direction.CW,
            )
        }
        canvas.drawPath(capsule, glyphPaint)

        // U-shaped cradle sweeping under the capsule, one arc on a circular Path.
        val cradle = Path().apply {
            arcTo(RectF(cx - s * 0.27f, cy - s * 0.17f, cx + s * 0.27f, cy + s * 0.37f), 0f, 180f, false)
        }
        canvas.drawPath(cradle, glyphStroke)

        // Stem: rounded line from the cradle bottom to the baseline.
        val stem = Path().apply {
            moveTo(cx, cy + s * 0.37f)
            lineTo(cx, cy + s * 0.45f)
        }
        canvas.drawPath(stem, glyphStroke)
    }

    private fun drawWaveform(canvas: Canvas, cx: Float, cy: Float, radius: Float) {
        if (sampleCount == 0) return
        val span = radius * 1.28f
        val step = span / SAMPLE_COUNT
        val startX = cx - span / 2f + step / 2f
        val stroke = Paint(Paint.ANTI_ALIAS_FLAG).apply {
            color = palette.accent
            style = Paint.Style.STROKE
            strokeCap = Paint.Cap.ROUND
            strokeWidth = (step * 0.5f).coerceAtLeast(dp(2).toFloat())
        }
        val maxHalf = radius * 0.52f
        for (index in 0 until SAMPLE_COUNT) {
            val value = samples[index]
            val half = (value * maxHalf).coerceIn(dp(1).toFloat(), maxHalf)
            val x = startX + step * index
            canvas.drawLine(x, cy - half, x, cy + half, stroke)
        }
    }

    private fun drawProcessing(canvas: Canvas, cx: Float, cy: Float, radius: Float) {
        val animatorsEnabled = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            ValueAnimator.areAnimatorsEnabled()
        } else {
            true
        }
        val dotRadius = dp(5).toFloat()
        val gap = radius * 0.42f
        glyphPaint.color = palette.accent
        for (index in 0 until 3) {
            val alpha = if (animatorsEnabled) {
                val distance = (processingPhase - index + 3) % 3
                when (distance) {
                    0 -> 255
                    1 -> 150
                    else -> 80
                }
            } else {
                170
            }
            glyphPaint.alpha = alpha
            val x = cx + (index - 1) * gap
            canvas.drawCircle(x, cy, dotRadius, glyphPaint)
        }
        glyphPaint.alpha = 255
        if (animatorsEnabled && isAttachedToWindow) {
            processingPhase = (processingPhase + 1) % 3
            postInvalidateDelayed(120L)
        }
    }

    private fun dp(value: Int): Int = (value * resources.displayMetrics.density).toInt()

    private companion object {
        const val SAMPLE_COUNT = 21
    }
}

