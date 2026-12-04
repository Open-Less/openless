package com.openless.app.mainui.screens

import android.content.Context
import android.graphics.Color
import android.view.Gravity
import android.view.View
import android.widget.LinearLayout
import com.openless.app.mainui.components.*

internal class NativeVocabularyRow(context: Context, private var entry: NativeVocabulary, private val theme: MainUiTheme,
    private val copy: MainUiCopy, open: () -> Unit
) : LinearLayout(context) {
    private var selecting = false
    private val check = MainUiViews.text(context, "", 16f, theme.text, true).apply {
        gravity = Gravity.CENTER; importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO
    }
    private val phrase = MainUiViews.text(context, "", 17f, theme.text).apply { importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO }
    private val disabled = MainUiViews.text(context, copy.text("已停用", "Disabled"), 12f, theme.secondaryText).apply { importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO }
    private val dot = View(context).apply { importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO }
    private val dividerPaint = android.graphics.Paint().apply { color = theme.outline; strokeWidth = context.dp(1f) }
    var dividerVisible = false
        set(value) { field = value; invalidate() }
    private val source get() = when (entry.source) {
        NativeVocabularySource.LEARNED -> copy.text("自动", "Learned")
        NativeVocabularySource.MANUAL -> copy.text("手动", "Manual")
        else -> copy.text("来源未知", "Unknown source")
    }
    init {
        orientation = HORIZONTAL; gravity = Gravity.CENTER_VERTICAL
        minimumHeight = context.dp(52)
        setPadding(context.dp(16), context.dp(10), context.dp(16), context.dp(10))
        background = ripple(Color.TRANSPARENT, context.dp(24f), null, theme.accent)
        addView(check, LayoutParams(context.dp(28), context.dp(28)).apply { marginEnd = context.dp(12) })
        addView(dot, LayoutParams(context.dp(8), context.dp(8)).apply { marginEnd = context.dp(12) })
        addView(phrase, LayoutParams(0, -2, 1f)); addView(disabled, LayoutParams(-2, -2))
        isFocusable = true
        setOnClickListener { if (isEnabled) open() }
        accessibilityDelegate = object : AccessibilityDelegate() {
            override fun onInitializeAccessibilityNodeInfo(host: View, info: android.view.accessibility.AccessibilityNodeInfo) {
                super.onInitializeAccessibilityNodeInfo(host, info)
                info.className = if (selecting) "android.widget.CheckBox" else "android.widget.Button"
                info.isCheckable = selecting; info.isChecked = isSelected
            }
        }
        bindEntry(entry)
    }
    fun bindEntry(value: NativeVocabulary) {
        entry = value
        phrase.text = value.phrase; phrase.setTextColor(if (value.enabled) theme.text else theme.secondaryText)
        disabled.visibility = if (value.enabled) GONE else VISIBLE
        dot.background = rounded(if (!value.enabled) theme.secondaryText else if (value.source == NativeVocabularySource.LEARNED) 0xff30b0c7.toInt() else theme.accent, context.dp(4f))
        bindSelection(selecting, isSelected)
    }
    override fun dispatchDraw(canvas: android.graphics.Canvas) {
        super.dispatchDraw(canvas)
        if (dividerVisible) canvas.drawLine(context.dp(36f), height - context.dp(0.5f), width - context.dp(16f), height - context.dp(0.5f), dividerPaint)
    }
    fun bindSelection(selecting: Boolean, selected: Boolean) {
        this.selecting = selecting; isSelected = selecting && selected
        check.visibility = if (selecting) VISIBLE else GONE
        check.text = if (isSelected) "✓" else ""
        check.background = rounded(if (isSelected) theme.accent else Color.TRANSPARENT, context.dp(14f), theme.outline)
        check.setTextColor(onAccentColor(theme.accent))
        contentDescription = listOf(entry.phrase, source, if (!entry.enabled) copy.text("已停用", "Disabled") else null,
            if (selecting) if (selected) copy.text("已选择", "Selected") else copy.text("未选择", "Not selected") else null)
            .filterNotNull().joinToString(", ")
    }
}

internal fun vocabularyEmpty(context: Context, title: String, detail: String, theme: MainUiTheme): LinearLayout =
    MainUiViews.column(context, 16).apply {
        gravity = Gravity.CENTER_HORIZONTAL
        addView(MainUiViews.text(context, title, 17f, theme.text, true).apply { gravity = Gravity.CENTER }, LinearLayout.LayoutParams(-1, -2))
        addView(MainUiViews.text(context, detail, 13f, theme.secondaryText).apply { gravity = Gravity.CENTER }, LinearLayout.LayoutParams(-1, -2).apply { topMargin = context.dp(6) })
    }
