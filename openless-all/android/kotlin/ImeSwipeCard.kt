package com.openless.app

import android.view.Gravity
import android.view.MotionEvent
import android.view.View
import android.view.ViewConfiguration
import android.widget.FrameLayout
import android.widget.LinearLayout
import kotlin.math.abs

/** Leave vertical drags to the history ScrollView and taps/long presses to the card. */
internal class ImeSwipeCard(
    private val card: View,
    private val actions: LinearLayout,
    private val opening: (ImeSwipeCard) -> Unit,
) : FrameLayout(card.context) {
    private val slop = ViewConfiguration.get(context).scaledTouchSlop
    private var x = 0f
    private var y = 0f
    private var offset = 0f
    private var dragging = false
    private val extent get() = actions.measuredWidth

    init {
        actions.visibility = INVISIBLE
        addView(actions, LayoutParams(0, -1, Gravity.RIGHT))
        addView(card, LayoutParams(-1, -2))
    }

    override fun onMeasure(w: Int, h: Int) {
        // Wider than the old 84% / 240dp tray: three labelled actions plus their
        // own rounded cards need real breathing room instead of a squeezed run.
        actions.layoutParams.width = minOf(MeasureSpec.getSize(w) * .94f, resources.displayMetrics.density * 330).toInt()
        super.onMeasure(w, h)
        actions.measure(MeasureSpec.makeMeasureSpec(actions.layoutParams.width, MeasureSpec.EXACTLY),
            MeasureSpec.makeMeasureSpec(measuredHeight, MeasureSpec.EXACTLY))
    }

    fun close() {
        card.translationX = 0f
        actions.visibility = INVISIBLE
        dragging = false
    }

    override fun onInterceptTouchEvent(e: MotionEvent): Boolean {
        if (!isEnabled) return true
        when (e.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                x = e.x; y = e.y; offset = card.translationX; dragging = false
            }
            MotionEvent.ACTION_MOVE -> {
                val dx = abs(e.x - x)
                if (dx > slop && dx > abs(e.y - y)) {
                    parent.requestDisallowInterceptTouchEvent(true)
                    opening(this)
                    dragging = true
                    actions.visibility = VISIBLE
                    slide(e.x)
                    return true
                }
            }
        }
        return false
    }

    private fun slide(position: Float) {
        card.translationX = (offset + position - x).coerceIn(-extent.toFloat(), 0f)
    }

    override fun onTouchEvent(e: MotionEvent): Boolean {
        if (!dragging) return false
        when (e.actionMasked) {
            MotionEvent.ACTION_MOVE -> slide(e.x)
            MotionEvent.ACTION_UP -> {
                slide(e.x)
                if (-card.translationX >= extent * .3f) card.translationX = -extent.toFloat() else close()
                dragging = false
            }
            MotionEvent.ACTION_CANCEL -> close()
        }
        return true
    }
}
