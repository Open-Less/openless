package com.openless.app

import android.content.Context
import android.util.TypedValue
import android.view.Gravity
import android.view.View
import android.widget.LinearLayout
import android.widget.TextView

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
            val voice = child.tag == "ime-toolbar-voice" || child.tag == "ime-toolbar-slot-voice"
            (child.layoutParams as LayoutParams).apply {
                width = ((if (voice) 256 else 90) * scale).toInt()
                height = (90 * scale).toInt()
                marginStart = if (i == 0) 0 else (40 * scale).toInt()
                leftMargin = marginStart
            }
            (child as? TextView)?.setTextSize(TypedValue.COMPLEX_UNIT_PX, (if (voice) 37f else 43f) * scale)
        }
    }
}
