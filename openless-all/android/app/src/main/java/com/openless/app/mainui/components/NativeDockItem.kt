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
