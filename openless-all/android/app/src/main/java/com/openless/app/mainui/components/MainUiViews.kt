package com.openless.app.mainui.components

import android.content.Context
import android.graphics.Typeface
import android.view.Gravity
import android.view.View
import android.view.accessibility.AccessibilityNodeInfo
import android.widget.Button
import android.widget.LinearLayout
import android.widget.ImageView
import android.widget.FrameLayout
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
        text(context, value, 34f, theme.text, true).apply {
            typeface = Typeface.create("sans-serif", Typeface.BOLD)
            if (android.os.Build.VERSION.SDK_INT >= 28) isAccessibilityHeading = true
        }

    fun subpageHeader(context: Context, title: CharSequence, theme: MainUiTheme,
                      onBack: () -> Unit): View = FrameLayout(context).apply {
        minimumHeight = context.dp(52)
        val text = text(context, title, 17f, theme.text, true).apply {
            gravity = Gravity.CENTER
            if (android.os.Build.VERSION.SDK_INT >= 28) isAccessibilityHeading = true
        }
        addView(text, FrameLayout.LayoutParams(-1, -2, Gravity.CENTER).apply {
            marginStart = context.dp(56); marginEnd = context.dp(56)
        })
        addView(action(context, "‹", theme, false, onBack).apply {
            contentDescription = if (java.util.Locale.getDefault().language == "zh") "返回" else "Back"
            background = dockGlass(context, theme)
            setPadding(0, 0, 0, 0)
            textSize = 28f
        }, FrameLayout.LayoutParams(context.dp(48), context.dp(48), Gravity.START or Gravity.CENTER_VERTICAL))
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

/** A settings section owns one shared card; asynchronous results append inside that card. */
class MainSettingsGroup(context: Context, title: CharSequence,
                        private val theme: MainUiTheme = MainUiTheme.from(context),
                        private val plain: Boolean = false) : LinearLayout(context) {
    val rows = MainUiViews.column(context).apply {
        background = rounded(theme.surface, context.dp(24).toFloat(), theme.outline)
        clipToOutline = true
    }

    init {
        orientation = VERTICAL
        addView(MainUiViews.text(context, title, 13f, theme.secondaryText).apply {
            setPadding(context.dp(16), 0, context.dp(16), context.dp(8))
            if (android.os.Build.VERSION.SDK_INT >= 28) isAccessibilityHeading = true
        })
        addView(rows, LayoutParams(-1, -2))
    }

    fun footer(value: CharSequence) {
        addView(MainUiViews.text(context, value, 13f, theme.secondaryText).apply {
            setPadding(context.dp(16), context.dp(8), context.dp(16), 0)
        }, LayoutParams(-1, -2))
    }

    private val dividers = mutableMapOf<View, View>()
    fun clearRows() { rows.removeAllViews(); dividers.clear() }
    fun addRow(row: MainSettingsRow) = addControl(row)
    fun addControl(control: View) {
        if (rows.childCount > 0) {
            val divider = View(context).apply {
                setBackgroundColor(theme.outline)
                importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO
            }
            dividers[control] = divider
            rows.addView(divider, LayoutParams(-1, context.dp(if (plain) 0.5f else 1f).toInt().coerceAtLeast(1)).apply { marginStart = context.dp(if (plain) 16 else 56); marginEnd = context.dp(if (plain) 0 else 16) })
        }
        rows.addView(control, LayoutParams(-1, -2))
    }
    fun updateDividers() {
        var precedingVisible = false
        for (index in 0 until rows.childCount) {
            val child = rows.getChildAt(index)
            if (child in dividers.values) continue
            val visible = child.visibility != GONE
            dividers[child]?.visibility = if (precedingVisible && visible) VISIBLE else GONE
            if (visible) precedingVisible = true
        }
    }
}

/** Settings-only row: a single TalkBack target, decorative icon/chevron, scalable sp copy. */
class MainSettingsRow(context: Context, title: CharSequence, value: CharSequence = "",
                      subtitle: CharSequence = "", iconRes: Int = android.R.drawable.ic_menu_preferences,
                      theme: MainUiTheme = MainUiTheme.from(context), glyph: SettingsGlyph? = null,
                      glyphColor: Int = theme.accent, featured: Boolean = false,
                      private val plain: Boolean = false, disclosure: Boolean = true,
                      valueColor: Int = theme.secondaryText,
                      onClick: (() -> Unit)? = null) : LinearLayout(context) {
    private val valueView = MainUiViews.text(context, value, if (plain) 14f else 17f, valueColor)
    private val choiceTint = theme.accent
    private val accessibleTitle = title
    private val accessibleSubtitle = subtitle
    private val labels = MainUiViews.column(context)
    private val titleView = MainUiViews.text(context, title, if (featured) 20f else if (plain) 16f else 17f, theme.text, featured || plain)
    private val large = context.resources.configuration.fontScale >= 1.3f
    private val chromeWidth = context.dp((if (plain) 0 else if (featured) 52 + 14 else 30 + 12) + if (onClick != null && disclosure) 15 + 8 else 0)
    private var stackedValue = large
    private var choice = false
    private fun arrangeValue(value: CharSequence, rowWidth: Int = width) {
        // Use rendered text widths, not character counts: CJK, narrow phones and
        // asynchronous status updates must not consume the title's entire column.
        val available = rowWidth - paddingLeft - paddingRight - chromeWidth
        val required = titleView.paint.measureText(accessibleTitle.toString()) +
            valueView.paint.measureText(value.toString()) + context.dp(12)
        val stack = large || (!plain && accessibleSubtitle.isNotEmpty()) || (rowWidth > 0 && required > available)
        if (valueView.parent == null || stack == stackedValue) return
        (valueView.parent as android.view.ViewGroup).removeView(valueView)
        stackedValue = stack
        if (stack) {
            valueView.maxWidth = Int.MAX_VALUE
            valueView.gravity = Gravity.START
            labels.addView(valueView, LayoutParams(-1, -2))
        } else {
            valueView.maxWidth = context.dp(160)
            valueView.gravity = Gravity.END
            addView(valueView, indexOfChild(labels) + 1, LayoutParams(-2, -2).apply { marginStart = context.dp(12) })
        }
    }
    fun bindValue(value: CharSequence, color: Int? = null) {
        if (color != null) valueView.setTextColor(color)
        valueView.text = value
        arrangeValue(value)
        valueView.visibility = if (value.isEmpty()) GONE else VISIBLE
        contentDescription = listOf(accessibleTitle, value, accessibleSubtitle).filter { it.isNotEmpty() }.joinToString(", ")
    }
    fun bindChoice(selected: Boolean) {
        choice = true
        isSelected = selected
        valueView.textSize = 18f
        bindValue(if (selected) "✓" else "")
        valueView.setTextColor(choiceTint)
        contentDescription = listOf(accessibleTitle, accessibleSubtitle,
            if (selected) { if (java.util.Locale.getDefault().language == "zh") "已选中" else "Selected" } else "")
            .filter { it.isNotEmpty() }.joinToString(", ")
    }
    override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
        arrangeValue(valueView.text, MeasureSpec.getSize(widthMeasureSpec))
        super.onMeasure(widthMeasureSpec, heightMeasureSpec)
    }
    init {
        orientation = HORIZONTAL
        gravity = Gravity.CENTER_VERTICAL
        minimumHeight = context.dp(if (featured) 88 else 52)
        val padY = context.dp(if (featured) 14 else if (plain) 12 else 8)
        setPadding(context.dp(16), padY, context.dp(16), padY)
        background = ripple(android.graphics.Color.TRANSPARENT, context.dp(24).toFloat(), null, theme.accent)
        val icon = ImageView(context).apply {
            if (glyph == null) {
                setImageResource(iconRes)
                imageTintList = android.content.res.ColorStateList.valueOf(glyphColor)
            } else setImageDrawable(SettingsGlyphDrawable(glyph, glyphColor))
            val inset = context.dp(if (featured) 16 else 5)
            setPadding(inset, inset, inset, inset)
            background = rounded((glyphColor and 0xffffff) or 0x26000000, context.dp(if (featured) 30f else 8f))
            importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO
        }
        val iconSize = context.dp(if (featured) 52 else 30)
        if (!plain) addView(icon, LayoutParams(iconSize, iconSize).apply { marginEnd = context.dp(if (featured) 14 else 12) })
        labels.addView(titleView)
        if (subtitle.isNotEmpty()) labels.addView(MainUiViews.text(context, subtitle, 13f, theme.secondaryText))
        valueView.visibility = if (value.isEmpty()) GONE else VISIBLE
        if (large) labels.addView(valueView)
        addView(labels, LayoutParams(0, -2, 1f))
        if (!large) addView(valueView.apply {
            maxWidth = context.dp(160)
            gravity = Gravity.END
        }, LayoutParams(-2, -2).apply { marginStart = context.dp(12) })
        if (onClick != null && disclosure) addView(ImageView(context).apply {
            setImageDrawable(SettingsGlyphDrawable(SettingsGlyph.CHEVRON, theme.secondaryText))
        }, LayoutParams(context.dp(15), context.dp(15)).apply { marginStart = context.dp(8) })
        fun decorative(view: View) {
            view.importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO
            if (view is android.view.ViewGroup) for (i in 0 until view.childCount) decorative(view.getChildAt(i))
        }
        for (i in 0 until childCount) decorative(getChildAt(i))
        arrangeValue(value)
        contentDescription = listOf(title, value, subtitle).filter { it.isNotEmpty() }.joinToString(", ")
        importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_YES
        isClickable = onClick != null
        isFocusable = onClick != null
        if (onClick != null) setOnClickListener { if (isEnabled) onClick() }
        accessibilityDelegate = object : View.AccessibilityDelegate() {
            override fun onInitializeAccessibilityNodeInfo(host: View, info: AccessibilityNodeInfo) {
                super.onInitializeAccessibilityNodeInfo(host, info)
                info.className = if (choice) "android.widget.RadioButton" else if (onClick != null) Button::class.java.name else TextView::class.java.name
                if (choice) { info.isCheckable = true; info.isChecked = host.isSelected }
            }
        }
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
