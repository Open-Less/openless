package com.openless.app.mainui.components

import android.animation.ValueAnimator
import android.app.Activity
import android.content.Context
import android.content.ContextWrapper
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.LinearGradient
import android.graphics.Paint
import android.graphics.Shader
import android.graphics.drawable.StateListDrawable
import android.view.Gravity
import android.view.View
import android.widget.Button
import android.widget.CompoundButton
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.SeekBar
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat

internal fun nativeMotionEnabled() = ValueAnimator.areAnimatorsEnabled()

class NativeTextField(context: Context, theme: MainUiTheme = MainUiTheme.from(context)) : EditText(context) {
    init {
        background = StateListDrawable().apply {
            addState(intArrayOf(android.R.attr.state_focused), rounded(theme.surface, context.dp(12f), theme.accent))
            addState(intArrayOf(), rounded(theme.canvas, context.dp(12f), theme.outline))
        }
        setPadding(context.dp(12), context.dp(10), context.dp(12), context.dp(10))
        minHeight = context.dp(48)
        textSize = 16f
        setTextColor(theme.text)
        setHintTextColor(theme.secondaryText)
        // Never save unsent form contents, including vault credentials, into instance state.
        isSaveEnabled = false
    }
}

/** Native checkable semantics and key handling, with a custom track and thumb. */
class NativeSwitch(context: Context, private val theme: MainUiTheme = MainUiTheme.from(context)) : CompoundButton(context) {
    private val paint = Paint(Paint.ANTI_ALIAS_FLAG)
    private var slide: ValueAnimator? = null
    private var fraction = 0f
    init {
        // CompoundButton itself has no checkbox/switch style enabling input. performClick()
        // toggles even when not clickable, masking dead real touches in programmatic tests.
        isClickable = true
        isFocusable = true
        buttonDrawable = null
        background = ripple(Color.TRANSPARENT, context.dp(12f), null, theme.accent)
        gravity = Gravity.START or Gravity.CENTER_VERTICAL
        minimumHeight = context.dp(52)
        setPaddingRelative(context.dp(16), context.dp(8), context.dp(76), context.dp(8))
        setTextColor(theme.text)
        textSize = 17f
    }
    override fun setChecked(checked: Boolean) {
        val changed = isChecked != checked
        super.setChecked(checked)
        if (!changed || isChecked != checked) return
        val target = if (checked) 1f else 0f
        slide?.cancel()
        if (isShown && isLaidOut && nativeMotionEnabled()) slide = ValueAnimator.ofFloat(fraction, target).apply {
            duration = 180L
            addUpdateListener { fraction = it.animatedValue as Float; invalidate() }
            start()
        } else { fraction = target; invalidate() }
    }
    override fun getAccessibilityClassName(): CharSequence = "android.widget.Switch"
    override fun onDraw(canvas: Canvas) {
        super.onDraw(canvas)
        val rtl = layoutDirection == LAYOUT_DIRECTION_RTL
        val w = context.dp(50f); val h = context.dp(30f)
        val x = if (rtl) context.dp(16f) else width - context.dp(16f) - w
        val y = (height - h) / 2
        paint.color = if (isChecked) theme.accent else theme.outline
        paint.alpha = if (isEnabled) 255 else 115
        canvas.drawRoundRect(x, y, x + w, y + h, h / 2, h / 2, paint)
        val f = if (rtl) 1f - fraction else fraction
        val thumb = x + h / 2 + (w - h) * f
        paint.color = 0x26000000
        canvas.drawCircle(thumb, height / 2f + context.dp(1f), context.dp(13f), paint)
        paint.color = Color.WHITE
        canvas.drawCircle(thumb, height / 2f, context.dp(12.5f), paint)
    }
    override fun onDetachedFromWindow() { slide?.cancel(); slide = null; fraction = if (isChecked) 1f else 0f; super.onDetachedFromWindow() }
}

/** Retains platform range actions/keyboard input; neither platform track nor thumb is rendered. */
class NativeSlider(context: Context, private val theme: MainUiTheme = MainUiTheme.from(context)) : SeekBar(context) {
    var snapSteps: Int = 0
        set(value) { field = value.coerceAtLeast(0); invalidate() }
    private val paint = Paint(Paint.ANTI_ALIAS_FLAG)
    init {
        progressDrawable = null
        thumb = null
        background = null
        minimumHeight = context.dp(48)
        val inset = context.dp(16)
        setPadding(inset, 0, inset, 0)
    }
    override fun onDraw(canvas: Canvas) {
        val left = paddingLeft.toFloat(); val right = (width - paddingRight).toFloat().coerceAtLeast(left)
        val rtl = layoutDirection == LAYOUT_DIRECTION_RTL
        val start = if (rtl) right else left
        val p = if (max > min) (progress - min).toFloat() / (max - min) else 0f
        val x = if (rtl) right - (right - left) * p else left + (right - left) * p
        val y = height / 2f
        paint.strokeWidth = context.dp(4f); paint.strokeCap = Paint.Cap.ROUND
        paint.color = theme.outline; canvas.drawLine(left, y, right, y, paint)
        paint.color = theme.accent; paint.alpha = if (isEnabled) 255 else 110
        canvas.drawLine(start, y, x, y, paint)
        if (snapSteps > 0) for (index in 0..snapSteps) {
            val tick = left + (right - left) * index / snapSteps
            paint.color = if (index <= progress) theme.accent else theme.outline
            canvas.drawCircle(tick, y, context.dp(3f), paint)
        }
        paint.color = 0x24000000
        canvas.drawCircle(x, y + context.dp(1.5f), context.dp(12f), paint)
        paint.color = Color.WHITE
        canvas.drawCircle(x, y, context.dp(11f), paint)
    }
}

class NativeLevelMeter(context: Context, private val theme: MainUiTheme = MainUiTheme.from(context)) : View(context) {
    private val paint = Paint(Paint.ANTI_ALIAS_FLAG)
    private var gradient: Shader? = null
    var progress = 0
        set(value) { val next = value.coerceIn(0, 100); if (field != next) { field = next; invalidate() } }
    init { minimumHeight = context.dp(10); importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO }
    override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
        setMeasuredDimension(resolveSize(context.dp(100), widthMeasureSpec), resolveSize(suggestedMinimumHeight, heightMeasureSpec))
    }
    override fun onSizeChanged(w: Int, h: Int, oldw: Int, oldh: Int) {
        gradient = if (w > 0) LinearGradient(0f, 0f, w.toFloat(), 0f, theme.accent, 0xff35b7b3.toInt(), Shader.TileMode.CLAMP) else null
    }
    override fun onDraw(canvas: Canvas) {
        val gap = context.dp(2f)
        val step = width / 16f
        if (step <= gap) return
        for (i in 0 until 16) {
            paint.shader = if (progress * 16 > i * 100) gradient else null
            if (paint.shader == null) paint.color = theme.outline
            val x = i * step
            canvas.drawRoundRect(x, 0f, x + step - gap, height.toFloat(), height / 2f, height / 2f, paint)
        }
        paint.shader = null
    }
}

/** Native button launching the same checked-option sheet used by preferences. */
class NativeOptionPicker(context: Context, title: String, labels: List<String>, theme: MainUiTheme,
                         initial: Int = 0, selected: (Int) -> Unit) : Button(context) {
    private var sheet: NativeSheetDialog? = null
    private var index = initial
    init {
        require(initial in labels.indices)
        isAllCaps = false
        textSize = 17f
        setTextColor(theme.text)
        gravity = Gravity.START or Gravity.CENTER_VERTICAL
        minimumHeight = context.dp(48)
        setPadding(context.dp(14), context.dp(8), context.dp(14), context.dp(8))
        background = ripple(theme.canvas, context.dp(12f), theme.outline, theme.accent)
        fun update() { text = "${labels[index]}  ⌄"; contentDescription = "$title, ${labels[index]}" }
        update()
        setOnClickListener {
            if (!isEnabled || sheet?.isShowing == true) return@setOnClickListener
            var candidate = index
            val copy = com.openless.app.mainui.screens.MainUiCopy()
            sheet = NativeSheetDialog.Builder(context, theme).setTitle(title)
                .setSingleChoiceItems(labels.toTypedArray(), index) { _, item -> candidate = item }
                .setNegativeButton(copy.text("取消", "Cancel"), null)
                .setPositiveButton(copy.text("完成", "Done")) { _, _ ->
                    if (isAttachedToWindow && isEnabled && candidate != index) { index = candidate; update(); selected(index) }
                }.show()
        }
    }
    fun closeSheet() { sheet?.dismiss(); sheet = null }
    override fun onDetachedFromWindow() { closeSheet(); super.onDetachedFromWindow() }
}

/** In-window ephemeral banner. It does not launch another window or consume taps. */
object NativeToast {
    private val tag = Any()
    fun show(context: Context, text: CharSequence, theme: MainUiTheme = MainUiTheme.from(context)) {
        var owner = context
        while (owner is ContextWrapper && owner !is Activity && owner.baseContext !== owner) owner = owner.baseContext
        val activity = owner as? Activity ?: return
        if (activity.isFinishing || activity.isDestroyed) return
        val root = activity.findViewById<FrameLayout>(android.R.id.content) ?: return
        root.findViewWithTag<View>(tag)?.let(root::removeView)
        val banner = MainUiViews.text(context, text, 14f, theme.text, true).apply {
            this.tag = NativeToast.tag
            gravity = Gravity.CENTER
            setPadding(context.dp(16), context.dp(10), context.dp(16), context.dp(10))
            background = dockGlass(context, theme)
            elevation = if (theme.canvas == Color.BLACK) 0f else context.dp(12f)
            isClickable = false
            isFocusable = false
            accessibilityLiveRegion = View.ACCESSIBILITY_LIVE_REGION_POLITE
        }
        val sysTop = ViewCompat.getRootWindowInsets(root)?.getInsets(WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout())?.top ?: 0
        root.addView(banner, FrameLayout.LayoutParams(-2, -2, Gravity.TOP or Gravity.CENTER_HORIZONTAL).apply {
            topMargin = sysTop + context.dp(56); marginStart = context.dp(20); marginEnd = context.dp(20)
        })
        if (nativeMotionEnabled()) {
            banner.alpha = 0f; banner.translationY = -context.dp(8f)
            banner.animate().alpha(1f).translationY(0f).setDuration(160L).start()
        }
        banner.postDelayed({ if (banner.parent === root) root.removeView(banner) }, 2300L)
    }
}
