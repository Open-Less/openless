package com.openless.app.mainui.components

import android.content.Context
import android.graphics.Typeface
import android.view.Gravity
import android.view.View
import android.view.accessibility.AccessibilityNodeInfo
import android.widget.Button
import android.widget.LinearLayout
import android.widget.TextView

/**
 * Small, resource-free building blocks. Callers supply all copy, data and actions.
 * Native compound controls and >=48dp targets follow Android guidance:
 * https://developer.android.com/develop/ui/views/layout/custom-views/custom-components
 * https://developer.android.com/guide/topics/ui/accessibility/apps
 */
object MainUiViews {
    fun column(context: Context, padding: Int = 0): LinearLayout = LinearLayout(context).apply {
        orientation = LinearLayout.VERTICAL
        setPadding(context.dp(padding), context.dp(padding), context.dp(padding), context.dp(padding))
    }

    fun text(context: Context, value: CharSequence, sizeSp: Float = 16f,
             color: Int = MainUiTheme.from(context).text, strong: Boolean = false): TextView =
        TextView(context).apply {
            text = value
            textSize = sizeSp
            setTextColor(color)
            typeface = if (strong) mediumTypeface else Typeface.create("sans-serif", Typeface.NORMAL)
            // Keep font padding and sp scaling; do not silently cap accessibility font scale.
            setLineSpacing(context.dp(2f), 1f)
        }

    fun heading(context: Context, value: CharSequence, theme: MainUiTheme = MainUiTheme.from(context)): TextView =
        text(context, value, 28f, theme.text, true).apply {
            if (android.os.Build.VERSION.SDK_INT >= 28) isAccessibilityHeading = true
        }

    fun card(context: Context, theme: MainUiTheme = MainUiTheme.from(context),
             padding: Int = MainUiSpace.CARD): LinearLayout = column(context, padding).apply {
        background = rounded(theme.surface, context.dp(MainUiSpace.CARD_RADIUS).toFloat(), theme.outline)
    }

    fun action(context: Context, label: CharSequence, theme: MainUiTheme = MainUiTheme.from(context),
               primary: Boolean = true, onClick: () -> Unit): Button = Button(context).apply {
        text = label
        isAllCaps = false
        textSize = 16f
        typeface = mediumTypeface
        minHeight = context.dp(MainUiSpace.TOUCH_MIN)
        minimumHeight = context.dp(MainUiSpace.TOUCH_MIN)
        setPadding(context.dp(16), context.dp(10), context.dp(16), context.dp(10))
        setTextColor(android.content.res.ColorStateList(
            arrayOf(intArrayOf(-android.R.attr.state_enabled), intArrayOf()),
            intArrayOf(theme.secondaryText, if (primary) onAccentColor(theme.accent) else theme.accent)
        ))
        background = ripple(if (primary) theme.accent else theme.surface,
            context.dp(MainUiSpace.CONTROL_RADIUS).toFloat(), if (primary) null else theme.outline, theme.text)
        setOnClickListener { if (isEnabled) onClick() }
    }
}

/** One semantic native row. Updating a binding replaces its callback and copy. */
class MainProductRow(context: Context, private val theme: MainUiTheme = MainUiTheme.from(context)) :
    LinearLayout(context) {
    private val labels = MainUiViews.column(context)
    private val titleView = MainUiViews.text(context, "", 16f, theme.text, true)
    private val subtitleView = MainUiViews.text(context, "", 13f, theme.secondaryText)
    private val trailingView = MainUiViews.text(context, "", 14f, theme.secondaryText)
    private var action: (() -> Unit)? = null

    init {
        val stacked = context.resources.configuration.fontScale >= 1.3f
        orientation = if (stacked) VERTICAL else HORIZONTAL
        gravity = if (stacked) Gravity.START else Gravity.CENTER_VERTICAL
        minimumHeight = context.dp(64)
        setPadding(context.dp(16), context.dp(12), context.dp(16), context.dp(12))
        background = ripple(theme.surface, context.dp(12).toFloat(), null, theme.accent)
        labels.addView(titleView)
        labels.addView(subtitleView)
        addView(labels, if (stacked) LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT)
            else LayoutParams(0, LayoutParams.WRAP_CONTENT, 1f))
        addView(trailingView, LayoutParams(LayoutParams.WRAP_CONTENT, LayoutParams.WRAP_CONTENT).apply {
            if (stacked) topMargin = context.dp(8) else marginStart = context.dp(12)
        })
        listOf(labels, titleView, subtitleView, trailingView).forEach {
            it.importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO
        }
        importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_YES
        setOnClickListener { if (isEnabled) action?.invoke() }
        accessibilityDelegate = object : View.AccessibilityDelegate() {
            override fun onInitializeAccessibilityNodeInfo(host: View, info: AccessibilityNodeInfo) {
                super.onInitializeAccessibilityNodeInfo(host, info)
                info.className = if (action != null) Button::class.java.name else TextView::class.java.name
            }
        }
    }

    fun bind(title: CharSequence, subtitle: CharSequence = "", trailing: CharSequence = "",
             enabled: Boolean = true, onClick: (() -> Unit)? = null) {
        titleView.text = title
        subtitleView.text = subtitle
        subtitleView.visibility = if (subtitle.isEmpty()) GONE else VISIBLE
        trailingView.text = trailing
        trailingView.visibility = if (trailing.isEmpty()) GONE else VISIBLE
        contentDescription = listOf(title, subtitle, trailing).filter { it.isNotEmpty() }.joinToString(", ")
        action = onClick
        isEnabled = enabled
        isClickable = onClick != null
        isFocusable = enabled && onClick != null
        alpha = if (enabled) 1f else 0.5f
    }
}
