package com.openless.app.mainui.screens

import android.content.Context
import android.graphics.Color
import android.graphics.drawable.InsetDrawable
import android.text.TextUtils
import android.view.Gravity
import android.widget.Button
import android.widget.FrameLayout
import android.widget.ImageView
import android.widget.LinearLayout
import com.openless.app.mainui.components.*

/** Prototype .style-card: 36dp icon, 16/13sp copy and a fixed action slot. Selection never resizes the card. */
internal class NativeStyleCard(context: Context, private val theme: MainUiTheme,
    private val use: () -> Unit, open: () -> Unit, menu: () -> Unit, remove: () -> Unit
) : LinearLayout(context) {
    private val title = MainUiViews.text(context, "", 16f, theme.text, true).apply { setSingleLine(true); ellipsize = TextUtils.TruncateAt.END }
    private val description = MainUiViews.text(context, "", 13f, theme.secondaryText).apply { setSingleLine(true); ellipsize = TextUtils.TruncateAt.END }
    val useButton: Button = MainUiViews.action(context, "", theme, false, use).apply {
        textSize = 13f; isSingleLine = true; minWidth = 0; minimumWidth = 0
        setPadding(0, 0, 0, 0); stateListAnimator = null; elevation = 0f
    }
    private val removeButton = MainUiViews.action(context, "×", theme, false, remove).apply {
        contentDescription = MainUiCopy().text("移除此风格", "Remove this style")
        textSize = 20f; setTextColor(theme.danger); setPadding(0, 0, 0, 0)
        stateListAnimator = null; elevation = 0f
        background = InsetDrawable(rounded((theme.danger and 0xffffff) or 0x18000000, context.dp(16f)), context.dp(8))
    }
    private val protected = MainUiViews.text(context, "", 12f, theme.secondaryText).apply { gravity = Gravity.CENTER }
    init {
        orientation = HORIZONTAL; gravity = Gravity.CENTER_VERTICAL; isBaselineAligned = false
        minimumHeight = context.dp(74)
        setPadding(context.dp(16), context.dp(12), context.dp(16), context.dp(12))
        addView(ImageView(context).apply {
            setImageDrawable(SettingsGlyphDrawable(SettingsGlyph.SPARKLE, theme.accent))
            setPadding(context.dp(9), context.dp(9), context.dp(9), context.dp(9))
            background = rounded(theme.accentSoft, context.dp(12f))
            importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO
        }, LayoutParams(context.dp(36), context.dp(36)).apply { marginEnd = context.dp(12) })
        addView(MainUiViews.column(context).apply {
            addView(title); addView(description, LayoutParams(-1, -2).apply { topMargin = context.dp(3) })
            importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS
        }, LayoutParams(0, -2, 1f))
        addView(FrameLayout(context).apply {
            addView(useButton, FrameLayout.LayoutParams(-1, context.dp(48), Gravity.CENTER))
            addView(removeButton, FrameLayout.LayoutParams(context.dp(48), context.dp(48), Gravity.CENTER))
            addView(protected, FrameLayout.LayoutParams(-1, context.dp(48), Gravity.CENTER))
        }, LayoutParams(context.dp(80), context.dp(48)).apply { marginStart = context.dp(12) })
        isFocusable = true; setOnClickListener { if (isEnabled) open() }
        setOnLongClickListener { if (isEnabled) { menu(); true } else false }
    }
    fun bind(style: NativeStyle, editing: Boolean, blocked: Boolean, canUse: Boolean, canRemove: Boolean) {
        val copy = MainUiCopy()
        title.text = style.name; description.text = style.description
        useButton.text = if (style.active) copy.text("使用中", "In use") else copy.text("使用", "Use")
        useButton.contentDescription = "${useButton.text}, ${style.name}"
        useButton.setTextColor(if (style.active) onAccentColor(theme.accent) else theme.accent)
        useButton.background = InsetDrawable(rounded(if (style.active) theme.accent else Color.TRANSPARENT, context.dp(16f),
            (theme.accent and 0xffffff) or 0x5c000000), 0, context.dp(8), 0, context.dp(8))
        useButton.visibility = if (editing) GONE else VISIBLE
        useButton.isEnabled = !blocked && !style.active && !editing && canUse
        removeButton.visibility = if (editing && style.removable) VISIBLE else GONE
        removeButton.isEnabled = !blocked && canRemove && editing && style.removable
        protected.text = if (style.builtin) copy.text("内置", "Built-in") else copy.text("不可移除", "Protected")
        protected.visibility = if (editing && !style.removable) VISIBLE else GONE
        background = rounded(theme.surface, context.dp(24f), if (style.active) (theme.accent and 0xffffff) or 0x5c000000 else theme.outline)
        contentDescription = listOf(style.name, style.description, if (style.active) copy.text("使用中", "In use") else if (!style.enabled) copy.text("已停用", "Disabled") else "").filter(String::isNotBlank).joinToString(", ")
        isEnabled = !blocked
    }
}
