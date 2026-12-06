package com.openless.app.mainui.components

import android.content.Context
import android.view.Gravity
import android.view.View
import android.widget.LinearLayout
import androidx.core.widget.doAfterTextChanged

/** P11 floating bottom search: pill, in-field clear and a separate close circle. */
internal class NativeMarketSearchBar(context: Context, initial: String, private val theme: MainUiTheme,
    placeholder: String?, input: (String) -> Unit) : LinearLayout(context) {
    constructor(context: Context, initial: String, theme: MainUiTheme, input: (String) -> Unit) : this(context, initial, theme, null, input)
    private fun t(zh: String, en: String) = if (java.util.Locale.getDefault().language == "zh") zh else en
    val field = NativeTextField(context, theme).apply {
        hint = placeholder ?: t("搜索风格", "Search styles")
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
        field.text.clear(); dismissKeyboard()
    }
    init {
        orientation = HORIZONTAL; gravity = Gravity.CENTER_VERTICAL; isBaselineAligned = false
        addView(LinearLayout(context).apply {
            orientation = HORIZONTAL; gravity = Gravity.CENTER_VERTICAL; isBaselineAligned = false
            background = dockGlass(context, theme, context.dp(24f))
            clipToOutline = true
            addView(android.widget.ImageView(context).apply {
                setImageDrawable(SettingsGlyphDrawable(SettingsGlyph.SEARCH, theme.secondaryText))
                setPadding(context.dp(12), context.dp(14), 0, context.dp(14))
                importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO
            }, LayoutParams(context.dp(32), context.dp(48)))
            // Do not inherit a device/theme EditText suggested height (57dp on
            // some hosts). The HTML shell is 48dp; allow only actual scaled text
            // metrics to grow it for accessibility, never the platform background.
            val fieldHeight = if (resources.configuration.fontScale <= 1.3f) context.dp(48) else
                maxOf(context.dp(48), field.paint.fontMetricsInt.let { it.bottom - it.top } + field.paddingTop + field.paddingBottom)
            addView(field, LayoutParams(0, fieldHeight, 1f)); addView(clear, LayoutParams(context.dp(48), context.dp(48)))
        }, LayoutParams(0, -2, 1f))
        addView(close, LayoutParams(context.dp(48), context.dp(48)).apply { marginStart = context.dp(10) })
        field.setOnFocusChangeListener { _, _ -> chrome() }
        field.doAfterTextChanged { value -> chrome(); input(value.toString()) }
        chrome()
    }
    private fun chrome() {
        clear.visibility = if (field.text.isNullOrEmpty()) GONE else VISIBLE
        close.visibility = VISIBLE
    }
    fun dismissKeyboard() {
        field.clearFocus()
        (context.getSystemService(Context.INPUT_METHOD_SERVICE) as? android.view.inputmethod.InputMethodManager)?.hideSoftInputFromWindow(field.windowToken, 0)
        chrome()
    }
    fun clearQuery() { field.text.clear() }
    fun setControlsEnabled(enabled: Boolean) { field.isEnabled = enabled; clear.isEnabled = enabled; close.isEnabled = enabled }
}
