package com.openless.app

import android.os.Handler
import android.os.Looper
import android.view.Gravity
import android.view.MotionEvent
import android.view.View
import android.view.ViewConfiguration
import android.widget.FrameLayout
import android.widget.GridLayout
import android.widget.TextView

/** One pointer owns the complete hold/slide/release. No selection is clamped to an edge. */
internal class ImeKeyboardSwipePicker(
    private val host: FrameLayout,
    private val palette: ImePalette,
    private val allowed: () -> Boolean,
    private val onTap: () -> Unit,
    private val onChoice: (String) -> Unit,
    private val feedback: () -> Unit = {},
) {
    private val handler = Handler(Looper.getMainLooper())
    private val options = ImeKeyboardChoices.all.filter { it.id !in listOf("pinyin14", "english") }
    private var anchor: View? = null
    private var pointer = -1
    private var held = false
    private var downX = 0f
    private var downY = 0f
    private var highlighted = -1
    private var bubble: GridLayout? = null
    val tracking: Boolean get() = pointer != -1
    private fun dp(n: Int) = (host.resources.displayMetrics.density * n).toInt()
    private val hold = Runnable {
        val key = anchor
        if (tracking && key != null && key.isAttachedToWindow && key.isShown && allowed()) {
            held = true
            val width = minOf(dp(152), host.width - dp(16)).coerceAtLeast(1)
            // Fit the column above the key, even on short landscape keyboards.
            val keyLocation = IntArray(2); val hostLocation = IntArray(2)
            key.getLocationOnScreen(keyLocation); host.getLocationOnScreen(hostLocation)
            val bottom = (keyLocation[1] - hostLocation[1] - dp(2)).coerceAtLeast(options.size)
            val height = minOf(dp(264), bottom) / options.size * options.size
            bubble = GridLayout(host.context).apply {
                tag = "ime-keyboard-swipe-picker"; columnCount = 1; rowCount = options.size
                elevation = dp(12).toFloat(); background = android.graphics.drawable.GradientDrawable().apply { setColor(palette.surface); cornerRadius=dp(20).toFloat() }; clipToOutline=true
                options.forEachIndexed { index, choice ->
                    addView(TextView(context).apply {
                        tag = "ime-keyboard-swipe-${choice.id}"
                        text = choice.label; textSize = 12f; gravity = Gravity.CENTER
                        setTextColor(palette.text); contentDescription = choice.label
                    }, GridLayout.LayoutParams(GridLayout.spec(index), GridLayout.spec(0)).apply {
                        this.width = width; this.height = height / options.size
                    })
                }
                host.addView(this, FrameLayout.LayoutParams(width, height))
                x = (keyLocation[0] - hostLocation[0] + key.width / 2f - width / 2f)
                    .coerceIn(dp(8).toFloat(), (host.width - width - dp(8)).coerceAtLeast(dp(8)).toFloat())
                y = (bottom - height).toFloat()
                bringToFront()
            }
            feedback()
        } else cancel()
    }
    fun bind(key: View) {
        key.setOnTouchListener { v, event -> touch(v, event) }
        key.setOnClickListener { if (allowed()) onTap() }
        key.addOnAttachStateChangeListener(object : View.OnAttachStateChangeListener {
            override fun onViewAttachedToWindow(v: View) = Unit
            override fun onViewDetachedFromWindow(v: View) { if (anchor === v) cancel() }
        })
    }
    fun touch(key: View, event: MotionEvent): Boolean {
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                cancel()
                if (!allowed()) return true
                anchor = key; pointer = event.getPointerId(0)
                downX = event.rawX; downY = event.rawY
                key.isPressed = true
                key.parent?.requestDisallowInterceptTouchEvent(true)
                val prefs = host.context.getSharedPreferences("openless_ime_ui", 0)
                handler.postDelayed(hold, prefs.getInt("ime_hold_delay", ViewConfiguration.getLongPressTimeout()).coerceIn(200, 1000).toLong())
            }
            MotionEvent.ACTION_POINTER_DOWN, MotionEvent.ACTION_POINTER_UP, MotionEvent.ACTION_CANCEL -> cancel()
            MotionEvent.ACTION_MOVE -> if (tracking) {
                if (!allowed() || event.findPointerIndex(pointer) < 0) cancel()
                else {
                    val up = downY - event.rawY
                    val lateral = kotlin.math.abs(event.rawX - downX)
                    val slop = ViewConfiguration.get(host.context).scaledTouchSlop
                    // Upward motion commonly begins before Android's hold timer fires.
                    if (!held && up >= dp(18) && up > lateral) {
                        handler.removeCallbacks(hold)
                        hold.run()
                    }
                    if (held) highlight(event.rawX, event.rawY)
                    else if (up < -slop || lateral > maxOf(slop.toFloat(), up)) cancel()
                }
            }
            MotionEvent.ACTION_UP -> if (tracking) {
                val valid = allowed() && event.getPointerId(event.actionIndex) == pointer
                if (held) highlight(event.rawX, event.rawY)
                val choice = options.getOrNull(highlighted)?.id.takeIf { held && valid }
                val slop = ViewConfiguration.get(host.context).scaledTouchSlop
                val tap = !held && valid && kotlin.math.abs(event.rawY - downY) <= slop &&
                    kotlin.math.abs(event.rawX - downX) <= slop
                cancel()
                if (choice != null) onChoice(choice) else if (tap) onTap()
            }
        }
        return true
    }
    private fun highlight(rawX: Float, rawY: Float) {
        val view = bubble ?: return
        val location = IntArray(2); host.getLocationOnScreen(location)
        val x = rawX - location[0] - view.x; val y = rawY - location[1] - view.y
        highlighted = if (x >= 0 && y >= 0 && x < view.layoutParams.width && y < view.layoutParams.height)
            (y / (view.layoutParams.height.toFloat() / options.size)).toInt().takeIf { it in options.indices } ?: -1
        else -1
        options.indices.forEach { index -> view.getChildAt(index).apply {
            isSelected = index == highlighted
            setBackgroundColor(if (isSelected) palette.accent else palette.surface)
        } }
    }
    fun cancel() {
        handler.removeCallbacks(hold)
        anchor?.isPressed = false; anchor?.parent?.requestDisallowInterceptTouchEvent(false)
        bubble?.let(host::removeView); bubble = null
        anchor = null; pointer = -1; held = false; highlighted = -1
    }
}
