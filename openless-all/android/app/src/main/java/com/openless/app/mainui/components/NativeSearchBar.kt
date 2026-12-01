package com.openless.app.mainui.components

import android.content.Context
import android.view.Gravity
import android.widget.LinearLayout
import androidx.core.widget.doAfterTextChanged

internal class NativeSearchBar(context: Context, placeholder: String, initial: String, theme: MainUiTheme,
                               onInput: (String) -> Unit) : LinearLayout(context) {
    init {
        orientation = HORIZONTAL
        gravity = Gravity.CENTER_VERTICAL
        val field = NativeTextField(context, theme).apply {
            hint = placeholder
            setSingleLine(true)
            setText(initial)
            filters = arrayOf(android.text.InputFilter.LengthFilter(160))
        }
        val clear = MainUiViews.action(context, "×", theme, false) { field.text.clear() }.apply {
            contentDescription = if (java.util.Locale.getDefault().language == "zh") "清除搜索" else "Clear search"
            setPadding(0, 0, 0, 0)
            background = dockGlass(context, theme)
            visibility = if (initial.isEmpty()) GONE else VISIBLE
        }
        addView(field, LayoutParams(0, -2, 1f))
        addView(clear, LayoutParams(context.dp(48), context.dp(48)).apply { marginStart = context.dp(8) })
        field.doAfterTextChanged { value ->
            clear.visibility = if (value.isNullOrEmpty()) GONE else VISIBLE
            onInput(value.toString())
        }
    }
}
