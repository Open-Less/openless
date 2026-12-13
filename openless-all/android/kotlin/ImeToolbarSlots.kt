package com.openless.app

import android.content.Context
import android.view.Gravity
import android.view.View
import android.widget.LinearLayout

/** Both hosts are centred on the keyboard. Round each design dimension exactly once. */
internal class ImeToolbarSlots(context: Context) : LinearLayout(context) {
    init {
        layoutDirection = View.LAYOUT_DIRECTION_LTR
        gravity = Gravity.CENTER
        clipChildren=false; clipToPadding=false
        isBaselineAligned = false
    }

    fun sizeSlots(scale: Float) {
        for (i in 0 until childCount) {
            val child = getChildAt(i)
            (child.layoutParams as LayoutParams).apply {
                width = (90 * scale).toInt()
                height = (90 * scale).toInt()
                marginStart = if (i == 0) 0 else (40 * scale).toInt()
                leftMargin = marginStart
            }
        }
    }
}
