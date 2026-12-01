package com.openless.app.mainui.screens

import android.content.Context
import android.graphics.Color
import android.view.Gravity
import android.view.View
import android.widget.ImageView
import android.widget.LinearLayout
import com.openless.app.mainui.components.*

internal class NativeVocabularyRow(context: Context, entry: NativeVocabulary, theme: MainUiTheme,
                                    copy: MainUiCopy, open: () -> Unit) : LinearLayout(context) {
    init {
        orientation = HORIZONTAL
        gravity = Gravity.CENTER_VERTICAL
        minimumHeight = context.dp(52)
        setPadding(context.dp(16), context.dp(10), context.dp(16), context.dp(10))
        background = ripple(Color.TRANSPARENT, context.dp(24f), null, theme.accent)
        val dark = Color.red(theme.canvas) < 64
        val (glyph, tint, source) = when (entry.source) {
            NativeVocabularySource.LEARNED -> Triple(SettingsGlyph.SPARKLE, if (dark) 0xff40cbdf.toInt() else 0xff14788a.toInt(), copy.text("自动", "Learned"))
            NativeVocabularySource.MANUAL -> Triple(SettingsGlyph.LEAF, if (dark) 0xff66d694.toInt() else 0xff218049.toInt(), copy.text("手动", "Manual"))
            NativeVocabularySource.UNKNOWN -> Triple(SettingsGlyph.UNKNOWN, theme.secondaryText, copy.text("来源未知", "Unknown source"))
        }
        val ink = if (entry.enabled) tint else theme.secondaryText
        addView(ImageView(context).apply {
            val padding = context.dp(8)
            setPadding(padding, padding, padding, padding)
            setImageDrawable(SettingsGlyphDrawable(glyph, ink))
            background = rounded((ink and 0xffffff) or 0x24000000, context.dp(8f))
            importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO
        }, LayoutParams(context.dp(32), context.dp(32)).apply { marginEnd = context.dp(14) })
        val stacked = context.resources.configuration.fontScale >= 1.3f
        val labels = MainUiViews.column(context)
        labels.addView(MainUiViews.text(context, entry.phrase, 17f, if (entry.enabled) theme.text else theme.secondaryText))
        addView(labels, LayoutParams(0, -2, 1f))
        val badgeText = if (entry.enabled) source else copy.text("已停用", "Disabled")
        val badge = MainUiViews.text(context, badgeText, 11f, ink, true).apply {
            setPadding(context.dp(8), context.dp(3), context.dp(8), context.dp(3))
            background = rounded((ink and 0xffffff) or 0x1f000000, context.dp(24f))
            importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO
        }
        if (stacked) labels.addView(badge, LayoutParams(-2, -2).apply { topMargin = context.dp(4) })
        else addView(badge, LayoutParams(-2, -2).apply { marginStart = context.dp(8) })
        labels.importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS
        contentDescription = listOf(entry.phrase, source, badgeText.takeUnless { it == source }).filterNotNull().joinToString(", ")
        isFocusable = true
        setOnClickListener { open() }
    }
}

internal fun vocabularyEmpty(context: Context, title: String, detail: String, theme: MainUiTheme): LinearLayout =
    MainUiViews.column(context, 16).apply {
        gravity = Gravity.CENTER_HORIZONTAL
        val slate = if (Color.red(theme.canvas) < 64) 0xff9aa4b8.toInt() else 0xff68748b.toInt()
        addView(ImageView(context).apply {
            val padding = context.dp(17)
            setPadding(padding, padding, padding, padding)
            setImageDrawable(SettingsGlyphDrawable(SettingsGlyph.LEAF, slate))
            background = rounded((slate and 0xffffff) or 0x20000000, context.dp(32f))
            importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
        }, LinearLayout.LayoutParams(context.dp(58), context.dp(58)))
        addView(MainUiViews.text(context, title, 17f, theme.text, true).apply { gravity = Gravity.CENTER },
            LinearLayout.LayoutParams(-1, -2).apply { topMargin = context.dp(12) })
        addView(MainUiViews.text(context, detail, 13f, theme.secondaryText).apply { gravity = Gravity.CENTER },
            LinearLayout.LayoutParams(-1, -2).apply { topMargin = context.dp(6) })
    }
