package com.openless.app

import android.animation.ValueAnimator
import android.content.Context
import android.graphics.Color
import android.graphics.Rect
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.widget.LinearLayout
import android.widget.TextView

/** The visible, scaled child rectangles ARE the hit rectangles; gaps are never actions. */
internal class ImeVoiceTargetRow(context: Context, private val palette: ImePalette, english: Boolean, compact: Boolean = false) : LinearLayout(context) {
    private fun dp(value: Int) = (value * resources.displayMetrics.density).toInt()
    private val titles = if (english) listOf("Polish", "Cancel", "Translate", "Hold")
        else listOf("润色", "取消", "翻译", "保持")
    init {
        tag = "ime-voice-slide-targets"
        orientation = HORIZONTAL
        gravity = Gravity.CENTER
        clipChildren = false
        clipToPadding = false
        layoutDirection = LAYOUT_DIRECTION_LTR
        setPadding(dp(6), dp(3), dp(6), dp(3))
        titles.forEachIndexed { index, title ->
            addView(TextView(context).apply {
                tag = "ime-voice-target-$index"
                text = title
                isSingleLine = true
                textSize = if (compact || english) 16f else 19f
                includeFontPadding = false
                setAutoSizeTextTypeUniformWithConfiguration(10, if (compact || english) 16 else 19, 1, android.util.TypedValue.COMPLEX_UNIT_SP)
                gravity = Gravity.CENTER
                typeface = Typeface.DEFAULT_BOLD
                contentDescription = title
                importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_YES
            }, LayoutParams(0, LayoutParams.MATCH_PARENT, 1f).apply {
                setMargins(dp(6), dp(2), dp(6), dp(2))
            })
        }
        select(ImeVoiceSlide.Target.NORMAL)
    }

    private val targetRects = List(4) { Rect() }
    fun visibleTargetRects(): List<Rect> {
        val origin = IntArray(2)
        rootView.getLocationOnScreen(origin)
        for (i in 0..3) {
            val child = getChildAt(i)
            val rect = targetRects[i]
            if (!child.isShown || !child.getGlobalVisibleRect(rect)) rect.setEmpty()
            else rect.offset(origin[0], origin[1])
        }
        return targetRects
    }

    fun visibleTargetRects(root: ViewGroup): List<Rect> {
        for (i in 0..3) {
            val child = getChildAt(i)
            val rect = targetRects[i]
            if (!child.isShown || child.width <= 0 || child.height <= 0) rect.setEmpty()
            else {
                rect.set(0, 0, child.width, child.height)
                root.offsetDescendantRectToMyCoords(child, rect)
            }
        }
        return targetRects
    }

    fun select(target: ImeVoiceSlide.Target) {
        val motion = ValueAnimator.areAnimatorsEnabled()
        for (i in 0..3) (getChildAt(i) as TextView).apply {
            val selected = target.ordinal == i + 1
            val color = when (i) {
                0 -> Color.rgb(99, 80, 153)
                1 -> Color.rgb(172, 53, 64)
                2 -> Color.rgb(38, 99, 146)
                else -> Color.rgb(35, 114, 78)
            }
            // No looping/pulsing animation. Reduced Motion uses only color/weight changes.
            // Keep a real gutter even in landscape (width grows, dp margins do not).
            scaleX = if (selected && motion) 1f + minOf(.08f, dp(10).toFloat() / width.coerceAtLeast(1)) else 1f
            scaleY = if (selected && motion) 1.08f else 1f
            background = GradientDrawable().apply {
                cornerRadius = dp(40).toFloat()
                setColor(if (selected) color else palette.key)
                setStroke(dp(if (selected) 2 else 1), if (selected) Color.WHITE else palette.auxiliary)
            }
            setTextColor(if (selected) Color.WHITE else palette.text)
            elevation = dp(if (selected) 2 else 0).toFloat()
            isSelected = selected
        }
    }
}
