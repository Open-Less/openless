package com.openless.app.mainui.components

import android.animation.ValueAnimator
import android.content.Context
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.view.animation.PathInterpolator
import android.widget.Button
import android.widget.LinearLayout

/** Persistent native buttons over one independently animated thumb. */
class NativeSegmentedControl(
    context: Context, labels: List<String>, private val theme: MainUiTheme,
    private val selectionChanged: (Int) -> Unit
) : LinearLayout(context) {
    private val paint = Paint(Paint.ANTI_ALIAS_FLAG).apply { color = theme.surface }
    private val border = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        color = theme.outline; style = Paint.Style.STROKE; strokeWidth = context.dp(0.5f)
    }
    private val buttons: List<Button>
    private var selected = 0
    private var fromX = 0f
    private var fromWidth = 0f
    private var motion: ValueAnimator? = null
    private val inset = context.dp(4f)
    init {
        require(labels.isNotEmpty())
        orientation = HORIZONTAL
        val dark = Color.red(theme.canvas) < 64
        background = rounded(if (dark) 0xff2c2c2e.toInt() else 0xfff2f2f7.toInt(), context.dp(64f))
        setPadding(context.dp(4), 0, context.dp(4), 0)
        buttons = labels.mapIndexed { index, label ->
            MainUiViews.action(context, label, theme, false) {
                if (selected != index) { select(index); selectionChanged(index) }
            }.apply {
                textSize = 14f
                setPadding(context.dp(2), context.dp(4), context.dp(2), context.dp(4))
                background = ripple(Color.TRANSPARENT, context.dp(32f), null, theme.accent)
                minimumWidth = 0; minWidth = 0
                addView(this, LayoutParams(0, -2, 1f))
            }
        }
        updateLabels()
    }
    fun setControlsEnabled(enabled: Boolean) { buttons.forEach { it.isEnabled = enabled } }
    fun select(index: Int, animate: Boolean = true) {
        require(index in buttons.indices)
        if (selected == index) return
        selected = index
        updateLabels()
        motion?.cancel(); motion = null
        if (!animate || !isLaidOut || !ValueAnimator.areAnimatorsEnabled() || fromWidth <= 0f) {
            snap(); return
        }
        val x = fromX; val width = fromWidth
        val target = buttons[index]
        motion = ValueAnimator.ofFloat(0f, 1f).apply {
            duration = 200L
            interpolator = PathInterpolator(0.22f, 1f, 0.36f, 1f)
            addUpdateListener {
                val p = it.animatedValue as Float
                fromX = x + (target.left - x) * p
                fromWidth = width + (target.width - width) * p
                invalidate()
            }
            start()
        }
    }
    private fun updateLabels() = buttons.forEachIndexed { index, button ->
        button.isSelected = index == selected
        button.setTextColor(if (button.isSelected) theme.text else theme.secondaryText)
    }
    private fun snap() {
        fromX = buttons[selected].left.toFloat()
        fromWidth = buttons[selected].width.toFloat()
        invalidate()
    }
    override fun onLayout(changed: Boolean, l: Int, t: Int, r: Int, b: Int) {
        super.onLayout(changed, l, t, r, b)
        if (motion?.isRunning != true) snap()
    }
    override fun dispatchDraw(canvas: Canvas) {
        val radius = (height - 2 * inset).coerceAtLeast(0f) / 2
        if (fromWidth > 0f) {
            canvas.drawRoundRect(fromX, inset, fromX + fromWidth, height - inset, radius, radius, paint)
            canvas.drawRoundRect(fromX, inset, fromX + fromWidth, height - inset, radius, radius, border)
        }
        super.dispatchDraw(canvas)
    }
    override fun onDetachedFromWindow() { motion?.cancel(); motion = null; super.onDetachedFromWindow() }
}
