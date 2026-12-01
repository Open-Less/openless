package com.openless.app.mainui.components

import android.content.Context
import android.graphics.drawable.Drawable
import android.text.TextUtils
import android.view.Gravity
import android.view.View
import android.view.accessibility.AccessibilityNodeInfo
import android.widget.Button
import android.widget.FrameLayout
import android.widget.ImageView
import android.widget.TextView

/** No Button style, compound drawables, baseline alignment, inset or implicit minimum dimensions. */
class NativeDockItem(context: Context, icon: Drawable, private val iconOnly: Boolean) : FrameLayout(context) {
    val image = ImageView(context).apply {
        setImageDrawable(icon)
        scaleType = ImageView.ScaleType.CENTER_INSIDE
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
        minimumWidth = 0; minimumHeight = 0
        setPadding(0, 0, 0, 0)
        isClickable = true
        isFocusable = true
        importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_YES
        addView(image); addView(caption)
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
        image.measure(MeasureSpec.makeMeasureSpec(side, MeasureSpec.EXACTLY), MeasureSpec.makeMeasureSpec(side, MeasureSpec.EXACTLY))
        val line = caption.paint.fontMetricsInt.let { it.descent - it.ascent }
        // At very large accessibility scales keep the icon intact; the full label remains on the accessible parent.
        val fits = !iconOnly && side + context.dp(3) + line <= h - context.dp(8)
        caption.visibility = if (fits) VISIBLE else GONE
        if (fits) caption.measure(MeasureSpec.makeMeasureSpec((w - context.dp(4)).coerceAtLeast(0), MeasureSpec.EXACTLY),
            MeasureSpec.makeMeasureSpec(line, MeasureSpec.EXACTLY))
        setMeasuredDimension(w, h)
    }
    override fun onLayout(changed: Boolean, l: Int, t: Int, r: Int, b: Int) {
        val gap = if (caption.visibility == VISIBLE) context.dp(3) else 0
        val total = image.measuredHeight + gap + if (caption.visibility == VISIBLE) caption.measuredHeight else 0
        val y = (height - total) / 2
        val x = (width - image.measuredWidth) / 2
        image.layout(x, y, x + image.measuredWidth, y + image.measuredHeight)
        if (caption.visibility == VISIBLE) {
            val labelX = (width - caption.measuredWidth) / 2
            val labelY = image.bottom + gap
            caption.layout(labelX, labelY, labelX + caption.measuredWidth, labelY + caption.measuredHeight)
        }
    }
}
