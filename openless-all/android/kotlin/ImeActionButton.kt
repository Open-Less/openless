package com.openless.app

import android.content.Context
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.RectF
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.graphics.drawable.StateListDrawable
import android.os.Handler
import android.os.Looper
import android.view.Gravity
import android.view.MotionEvent
import android.view.View
import android.view.ViewConfiguration
import android.widget.TextView
import kotlin.math.abs

/** Shared action button supporting tap, hold/repeat, and upward swipe gestures. */
internal class ImeActionButton(
    context: Context,
    private val palette: ImePalette,
    label: String,
    description: String = label,
    accent: Boolean = false,
    private val onAction: () -> Unit,
    private val onHold: (() -> Unit)? = null,
    private val repeatOnHold: Boolean = false,
    private val onSwipeUp: (() -> Unit)? = null,
    private val holdDelayMs: Long = 500L,
    private val onFeedback: () -> Unit = {},
    interactionPolicy: ImeInteractionPolicy = ImeInteractionPolicy.DEFAULT,
) : TextView(context) {

    private val handler = Handler(Looper.getMainLooper())
    private val touchSlop = ViewConfiguration.get(context).scaledTouchSlop

    private var tracking = false
    private var pointerId = -1
    private var downX = 0f
    private var downY = 0f
    private var movedOutside = false
    private var swipeArmed = false
    private var holdFired = false
    private var repeating = false
    private var policy = interactionPolicy

    /** Optional small top hint (e.g. `0` on the stroke space key). */
    var topHint: String? = null
    /** Draw the microphone glyph instead of the text label (stroke space key). */
    var micIcon: Boolean = false
    /** Draw the small tray slot under the microphone. */
    var trayIcon: Boolean = false
    /** Draw a small globe badge in the upper-right corner (language key). */
    var globeIcon: Boolean = false

    private val holdRunnable = object : Runnable {
        override fun run() {
            if (!tracking || !isAttachedToWindow || !isShown || !isEnabled) return
            if (repeatOnHold) {
                repeating = true
                holdFired = true
                onAction()
                onFeedback()
                if (tracking && isAttachedToWindow && isShown && isEnabled) handler.postDelayed(this, policy.repeatIntervalMs)
            } else {
                val hold = onHold ?: return
                holdFired = true
                onFeedback()
                hold()
            }
        }
    }

    init {
        text = label
        textSize = 17f
        gravity = Gravity.CENTER
        includeFontPadding = false
        maxLines = 1
        setTextColor(if (accent) WHITE else palette.text)
        background = stateBackground(accent)
        setPadding(dp(3), 0, dp(3), 0)
        isClickable = true
        isLongClickable = onHold != null || repeatOnHold
        isFocusable = true
        contentDescription = description
    }

    private val customMainPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply { textAlign = Paint.Align.CENTER }
    private val customSubPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply { textAlign = Paint.Align.CENTER }

    private fun drawGlobe(canvas: Canvas) {
        if (!globeIcon || width <= 0 || height <= 0) return
        val gp = Paint(Paint.ANTI_ALIAS_FLAG).apply {
            color = palette.secondaryText
            style = Paint.Style.STROKE
            strokeWidth = dpf(1.15f)
            strokeCap = Paint.Cap.ROUND
            strokeJoin = Paint.Join.ROUND
        }
        val rad = minOf(dpf(4.2f), minOf(width, height) * .16f).coerceAtLeast(dpf(2f))
        val cx = width - rad - dpf(4.5f)
        val cy = rad + dpf(4.5f)
        canvas.drawCircle(cx, cy, rad, gp)
        canvas.drawOval(RectF(cx - rad * .48f, cy - rad, cx + rad * .48f, cy + rad), gp)
        canvas.drawLine(cx - rad, cy, cx + rad, cy, gp)
    }

    override fun onDraw(canvas: Canvas) {
        if (ImeKeyGeometry.drawPunctuation(this, canvas)) return
        val raw = text?.toString().orEmpty()
        if (micIcon && width > 0 && height > 0) {
            background?.apply { setBounds(0, 0, width, height); draw(canvas) }
            val w = width.toFloat()
            val h = height.toFloat()
            val cx = w / 2f
            topHint?.takeIf { it.isNotEmpty() }?.let { hint ->
                val hintPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
                    color = palette.secondaryText
                    textAlign = Paint.Align.CENTER
                    typeface = this@ImeActionButton.typeface
                    textSize = minOf(dpf(11f), h * .20f).coerceAtLeast(dpf(8f))
                }
                val fmp = hintPaint.fontMetrics
                canvas.drawText(hint, cx, dpf(3f) - fmp.ascent, hintPaint)
            }
            val micPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply { color = palette.secondaryText }
            ImeIcons.microphone(canvas, micPaint, cx, h * .50f, minOf(w * .40f, h * .34f))
            if (trayIcon) {
                val trayPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
                    color = palette.secondaryText
                    style = Paint.Style.STROKE
                    strokeWidth = dpf(1.4f)
                    strokeCap = Paint.Cap.ROUND
                }
                val half = minOf(w * .24f, dpf(26f))
                val top = h * .82f
                val bottom = minOf(h - dpf(3f), top + dpf(6f))
                canvas.drawRoundRect(RectF(cx - half, top, cx + half, bottom), dpf(3f), dpf(3f), trayPaint)
            }
            return
        }
        if ('\n' !in raw || width <= 0 || height <= 0) {
            super.onDraw(canvas)
            drawGlobe(canvas)
            return
        }
        background?.apply {
            setBounds(0, 0, width, height)
            draw(canvas)
        }
        val split = raw.indexOf('\n')
        val first = raw.substring(0, split)
        val second = raw.substring(split + 1)
        val isDigitHint = first.length == 1 && first[0].isDigit()
        val w = width.toFloat()
        val h = height.toFloat()
        val cx = w / 2f

        if (isDigitHint) {
            customSubPaint.color = palette.secondaryText
            customSubPaint.alpha = 190
            customSubPaint.textSize = minOf(dpf(10f), h * 0.22f).coerceAtLeast(dpf(8f))
            val sfm = customSubPaint.fontMetrics
            canvas.drawText(first, cx, dpf(3f) - sfm.ascent, customSubPaint)

            customMainPaint.color = currentTextColor
            customMainPaint.typeface = typeface ?: Typeface.DEFAULT
            val baseSize = minOf(textSize, h * 0.42f).coerceAtLeast(dpf(11f))
            customMainPaint.textSize = fitWidth(customMainPaint, second, baseSize, w - dpf(6f))
            val fm = customMainPaint.fontMetrics
            val cy = h * 0.58f
            canvas.drawText(second, cx, cy - (fm.ascent + fm.descent) / 2f, customMainPaint)
        } else {
            val baseMain = minOf(textSize, h * 0.34f).coerceAtLeast(dpf(10f))
            customMainPaint.color = currentTextColor
            customMainPaint.typeface = typeface ?: Typeface.DEFAULT
            customMainPaint.textSize = fitWidth(customMainPaint, first, baseMain, w - dpf(6f))
            val mfm = customMainPaint.fontMetrics

            val baseSub = minOf(dpf(10f), h * 0.22f).coerceAtLeast(dpf(8f))
            customSubPaint.color = palette.secondaryText
            customSubPaint.alpha = 220
            customSubPaint.textSize = fitWidth(customSubPaint, second, baseSub, w - dpf(6f))
            val sfm = customSubPaint.fontMetrics

            val gap = dpf(2f)
            val totalH = (mfm.descent - mfm.ascent) + gap + (sfm.descent - sfm.ascent)
            val top = (h - totalH) / 2f
            canvas.drawText(first, cx, top - mfm.ascent, customMainPaint)
            canvas.drawText(second, cx, top + (mfm.descent - mfm.ascent) + gap - sfm.ascent, customSubPaint)
        }
        drawGlobe(canvas)
    }

    private fun fitWidth(paint: Paint, label: String, startSize: Float, maxWidth: Float): Float {
        paint.textSize = startSize
        val measured = paint.measureText(label)
        if (measured <= maxWidth || measured <= 0f || maxWidth <= 0f) return startSize
        return (startSize * (maxWidth / measured)).coerceAtLeast(dpf(8f))
    }

    private fun dpf(value: Float): Float = value * resources.displayMetrics.density

    private fun stateBackground(accent: Boolean): StateListDrawable {
        val normal = GradientDrawable().apply {
            cornerRadius = dp(6).toFloat()
            setColor(if (accent) palette.accent else palette.key)
        }
        val pressed = GradientDrawable().apply {
            cornerRadius = dp(6).toFloat()
            setColor(if (accent) palette.accent else palette.pressed)
        }
        val disabled = GradientDrawable().apply {
            cornerRadius = dp(6).toFloat()
            setColor(palette.auxiliary)
        }
        return StateListDrawable().apply {
            addState(intArrayOf(android.R.attr.state_pressed, android.R.attr.state_enabled), pressed)
            addState(intArrayOf(android.R.attr.state_enabled), normal)
            addState(intArrayOf(), disabled)
        }
    }

    override fun onTouchEvent(event: MotionEvent): Boolean {
        if (event.pointerCount != 1) {
            cancelInteraction()
            return true
        }
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                if (!isEnabled) {
                    cancelInteraction()
                    return true
                }
                cancelInteraction()
                tracking = true
                pointerId = event.getPointerId(0)
                downX = event.x
                downY = event.y
                movedOutside = false
                swipeArmed = false
                holdFired = false
                repeating = false
                isPressed = true
                onFeedback()
                if (isAttachedToWindow) handler.postDelayed(holdRunnable, holdDelayMs)
                return true
            }

            MotionEvent.ACTION_MOVE -> {
                if (!tracking || event.getPointerId(0) != pointerId) return true
                val dx = event.x - downX
                val dy = event.y - downY
                val swipe = onSwipeUp
                // Upward swipe triggers as soon as the gesture qualifies, even while
                // the finger is still inside the key bounds (no need to leave the key).
                if (swipe != null && !holdFired && !swipeArmed && qualifiesSwipe(dx, dy)) {
                    swipeArmed = true
                    isPressed = false
                    handler.removeCallbacks(holdRunnable)
                    return true
                }
                if (inside(event.x, event.y)) {
                    if (!movedOutside && !swipeArmed) isPressed = true
                    return true
                }
                if (swipe != null && qualifiesSwipe(dx, dy)) {
                    swipeArmed = true
                    isPressed = false
                    handler.removeCallbacks(holdRunnable)
                } else {
                    movedOutside = true
                    isPressed = false
                    handler.removeCallbacks(holdRunnable)
                }
                return true
            }

            MotionEvent.ACTION_UP -> {
                if (!tracking || event.getPointerId(0) != pointerId) {
                    cancelInteraction()
                    return true
                }
                val dx = event.x - downX
                val dy = event.y - downY
                val wasHold = holdFired
                val wasRepeat = repeating
                val wasOutside = movedOutside
                val wasSwipeArmed = swipeArmed
                cancelInteraction()
                if (!isEnabled) return true
                if (wasHold || wasRepeat) return true
                val swipe = onSwipeUp
                if (!wasOutside && swipe != null && qualifiesSwipe(dx, dy)) {
                    swipe()
                    return true
                }
                if (wasOutside || wasSwipeArmed) return true
                if (!inside(event.x, event.y)) return true
                commitClick(withFeedback = false)
                return true
            }

            MotionEvent.ACTION_CANCEL -> {
                cancelInteraction()
                return true
            }
        }
        return super.onTouchEvent(event)
    }

    override fun performClick(): Boolean {
        val wasTracking = tracking
        if (wasTracking) cancelInteraction()
        if (!isEnabled) return false
        commitClick(withFeedback = !wasTracking)
        return true
    }

    override fun performLongClick(): Boolean {
        if (!isEnabled) return false
        val wasTracking = tracking
        if (wasTracking) handler.removeCallbacks(holdRunnable)
        return commitHold(withFeedback = !wasTracking)
    }

    private fun commitClick(withFeedback: Boolean) {
        super.performClick()
        if (withFeedback) onFeedback()
        onAction()
    }

    private fun commitHold(withFeedback: Boolean): Boolean {
        val hold = onHold
        if (hold != null) {
            if (tracking) holdFired = true
            if (withFeedback) onFeedback()
            hold()
            return true
        }
        if (repeatOnHold) {
            if (tracking) holdFired = true
            if (withFeedback) onFeedback()
            onAction()
            return true
        }
        return false
    }

    fun applyInteractionPolicy(policy: ImeInteractionPolicy) {
        if (policy == this.policy) return
        cancelInteraction()
        this.policy = policy
    }

    fun cancelInteraction() {
        handler.removeCallbacksAndMessages(null)
        tracking = false
        pointerId = -1
        movedOutside = false
        swipeArmed = false
        holdFired = false
        repeating = false
        isPressed = false
    }

    override fun onDetachedFromWindow() {
        cancelInteraction()
        super.onDetachedFromWindow()
    }

    private fun inside(x: Float, y: Float): Boolean = x >= 0f && y >= 0f && x < width && y < height

    private fun qualifiesSwipe(dx: Float, dy: Float): Boolean {
        val threshold = swipeThreshold()
        val horizontalLimit = maxOf(width.toFloat(), dp(72).toFloat())
        return dy < -threshold && abs(dy) > abs(dx) * 0.55f && abs(dx) <= horizontalLimit
    }

    private fun swipeThreshold(): Float = maxOf(touchSlop.toFloat(), dp(10).toFloat())

    private fun dp(value: Int): Int = (value * resources.displayMetrics.density).toInt()

    private companion object {
        const val WHITE = 0xFFFFFFFF.toInt()
    }
}
