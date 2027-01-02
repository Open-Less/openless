package com.openless.app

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

/** The visible child rectangles ARE the hit rectangles; gaps are never actions. */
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
        setPadding(0, dp(6), 0, dp(6))
        titles.forEachIndexed { index, title ->
            addView(TextView(context).apply {
                tag = "ime-voice-target-$index"
                text = title
                isSingleLine = true
                textSize = 16f
                includeFontPadding = false
                setAutoSizeTextTypeUniformWithConfiguration(11, if (compact) 14 else 16, 1, android.util.TypedValue.COMPLEX_UNIT_SP)
                gravity = Gravity.CENTER
                typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL)
                contentDescription = title
                importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_YES
            }, LayoutParams(0, LayoutParams.MATCH_PARENT, 1f).apply {
                setMargins(dp(5), 0, dp(5), 0)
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
        for (i in 0..3) (getChildAt(i) as TextView).apply {
            val selected = target.ordinal == i + 1
            val color = if (target == ImeVoiceSlide.Target.CANCEL) palette.error else palette.accent
            background = GradientDrawable().apply {
                cornerRadius = dp(16).toFloat()
                setColor(if (selected) color else palette.key)
            }
            setTextColor(if (selected) Color.WHITE else palette.text)
            isSelected = selected
        }
    }
}
