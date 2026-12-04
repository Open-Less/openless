package com.openless.app.mainui.components

import android.content.Context
import android.view.Gravity
import android.view.View
import android.widget.LinearLayout
import androidx.core.widget.doAfterTextChanged

/** P11 floating bottom search: pill, in-field clear and a separate close circle. */
internal class NativeMarketSearchBar(context: Context, initial: String, private val theme: MainUiTheme, input: (String) -> Unit) : LinearLayout(context) {
    private fun t(zh: String, en: String) = if (java.util.Locale.getDefault().language == "zh") zh else en
    val field = NativeTextField(context, theme).apply {
        hint = t("搜索风格", "Search styles")
        contentDescription = hint
        setSingleLine(true); setText(initial)
        filters = arrayOf(android.text.InputFilter.LengthFilter(160))
        background = null; minimumHeight = context.dp(48)
        setPadding(context.dp(12), context.dp(8), context.dp(4), context.dp(8))
    }
    private fun iconButton(label: String, floating: Boolean, action: () -> Unit) = android.widget.ImageButton(context).apply {
        contentDescription = label
        setImageDrawable(SettingsGlyphDrawable(SettingsGlyph.CLOSE, theme.text))
        setPadding(context.dp(15), context.dp(15), context.dp(15), context.dp(15))
        background = if (floating) dockGlass(context, theme) else null
        stateListAnimator = null; elevation = 0f
        setOnClickListener { if (isEnabled) action() }
    }
    private val clear = iconButton(t("清空搜索", "Clear search"), false) { field.text.clear() }
    private val close = iconButton(t("关闭搜索", "Close search"), true) {
        field.text.clear(); field.clearFocus()
        (context.getSystemService(Context.INPUT_METHOD_SERVICE) as? android.view.inputmethod.InputMethodManager)?.hideSoftInputFromWindow(field.windowToken, 0)
        chrome()
    }
    init {
        orientation = HORIZONTAL; gravity = Gravity.CENTER_VERTICAL; isBaselineAligned = false
        addView(LinearLayout(context).apply {
            orientation = HORIZONTAL; gravity = Gravity.CENTER_VERTICAL; isBaselineAligned = false
            background = dockGlass(context, theme, context.dp(24f))
            addView(android.widget.ImageView(context).apply {
                setImageDrawable(SettingsGlyphDrawable(SettingsGlyph.SEARCH, theme.secondaryText))
                setPadding(context.dp(12), context.dp(14), 0, context.dp(14))
                importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO
            }, LayoutParams(context.dp(32), context.dp(48)))
            addView(field, LayoutParams(0, -2, 1f)); addView(clear, LayoutParams(context.dp(48), context.dp(48)))
        }, LayoutParams(0, -2, 1f))
        addView(close, LayoutParams(context.dp(48), context.dp(48)).apply { marginStart = context.dp(10) })
        field.setOnFocusChangeListener { _, _ -> chrome() }
        field.doAfterTextChanged { value -> chrome(); input(value.toString()) }
        chrome()
    }
    private fun chrome() {
        clear.visibility = if (field.text.isNullOrEmpty()) GONE else VISIBLE
        close.visibility = if (field.hasFocus() || !field.text.isNullOrEmpty()) VISIBLE else GONE
    }
    fun clearQuery() { field.text.clear() }
    fun setControlsEnabled(enabled: Boolean) { field.isEnabled = enabled; clear.isEnabled = enabled; close.isEnabled = enabled }
}
