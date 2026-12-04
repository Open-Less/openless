package com.openless.app.mainui.components

import android.content.Context
import android.graphics.drawable.Drawable
import android.text.TextUtils
import android.view.Gravity
import android.view.View
import android.view.accessibility.AccessibilityNodeInfo
import android.widget.Button
import android.widget.LinearLayout
import android.widget.ImageView
import android.widget.TextView

/** No Button style, compound drawables, baseline alignment, inset or implicit minimum dimensions. */
class NativeDockItem(context: Context, icon: Drawable, private val iconOnly: Boolean) : LinearLayout(context) {
    internal var pressScale = 1f
        private set
    private var pressMotion: android.animation.ValueAnimator? = null
    private fun stopPress() { val old = pressMotion; pressMotion = null; old?.cancel(); pressScale = 1f; invalidate() }
    private fun press(target: Float, rebound: Boolean) {
        val old = pressMotion; pressMotion = null; old?.cancel()
        if (!isShown || !isLaidOut || !nativeMotionEnabled()) { pressScale = 1f; invalidate(); return }
        val values = if (rebound) floatArrayOf(pressScale, 1.015f, 1f) else floatArrayOf(pressScale, target)
        val animator = android.animation.ValueAnimator.ofFloat(*values).apply {
            duration = if (rebound) 240L else if (target < 1f) 80L else 160L
            interpolator = android.view.animation.PathInterpolator(0.22f, 1f, 0.36f, 1f)
            addUpdateListener { pressScale = it.animatedValue as Float; invalidate() }
            addListener(object : android.animation.AnimatorListenerAdapter() {
                override fun onAnimationEnd(animation: android.animation.Animator) {
                    if (pressMotion === animation) { pressMotion = null; pressScale = target; invalidate() }
                }
            })
        }
        pressMotion = animator; animator.start()
    }
    override fun onTouchEvent(event: android.view.MotionEvent): Boolean {
        val handled = super.onTouchEvent(event)
        if (isEnabled) when (event.actionMasked) {
            android.view.MotionEvent.ACTION_DOWN -> press(0.92f, false)
            android.view.MotionEvent.ACTION_UP -> press(1f, true)
            android.view.MotionEvent.ACTION_CANCEL -> press(1f, false)
        }
        return handled
    }
    override fun dispatchDraw(canvas: android.graphics.Canvas) {
        val save = canvas.save()
        canvas.scale(pressScale, pressScale, width / 2f, height / 2f)
        super.dispatchDraw(canvas)
        canvas.restoreToCount(save)
    }
    override fun setEnabled(enabled: Boolean) { super.setEnabled(enabled); if (!enabled) stopPress() }
    override fun onDetachedFromWindow() { stopPress(); super.onDetachedFromWindow() }
    val image = ImageView(context).apply {
        setImageDrawable(icon)
        scaleType = ImageView.ScaleType.FIT_CENTER
        importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO
    }
    val caption = TextView(context).apply {
        textSize = 10f
        typeface = mediumTypeface
        includeFontPadding = false
        setLineSpacing(0f, 1f)
        gravity = Gravity.CENTER
        maxLines = 1
        ellipsize = TextUtils.TruncateAt.END
        setHorizontallyScrolling(false)
        importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO
    }
    var text: CharSequence
        get() = caption.text
        set(value) { if (caption.text != value) caption.text = value; contentDescription = value }
    val currentTextColor: Int get() = caption.currentTextColor
    fun setTextColor(color: Int) { caption.setTextColor(color) }
    init {
        orientation = VERTICAL
        gravity = Gravity.CENTER
        setBaselineAligned(false)
        minimumWidth = 0; minimumHeight = 0
        setPadding(0, 0, 0, 0)
        isClickable = true
        isFocusable = true
        importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_YES
        addView(image, LayoutParams(context.dp(22), context.dp(22)))
        addView(caption, LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT).apply {
            topMargin = context.dp(3)
            leftMargin = context.dp(2); rightMargin = context.dp(2)
        })
        accessibilityDelegate = object : AccessibilityDelegate() {
            override fun onInitializeAccessibilityNodeInfo(host: View, info: AccessibilityNodeInfo) {
                super.onInitializeAccessibilityNodeInfo(host, info)
                info.className = Button::class.java.name
            }
        }
    }
    override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
        val w = MeasureSpec.getSize(widthMeasureSpec)
        val h = MeasureSpec.getSize(heightMeasureSpec)
        val side = context.dp(22).coerceAtMost(w).coerceAtMost(h)
        image.layoutParams.apply { width = side; height = side }
        val line = caption.paint.fontMetricsInt.let { it.descent - it.ascent }
        // At very large accessibility scales keep the icon intact; the full label remains on the accessible parent.
        val fits = !iconOnly && side + context.dp(3) + line <= h - context.dp(8)
        caption.visibility = if (fits) VISIBLE else GONE
        caption.layoutParams.height = line
        super.onMeasure(widthMeasureSpec, heightMeasureSpec)
    }
}
