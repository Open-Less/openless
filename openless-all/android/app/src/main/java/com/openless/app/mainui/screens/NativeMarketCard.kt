package com.openless.app.mainui.screens

import android.content.Context
import android.graphics.Color
import android.graphics.drawable.InsetDrawable
import android.text.TextUtils
import android.view.Gravity
import android.widget.LinearLayout
import com.openless.app.mainui.components.*

/** P11: 16/13/12sp catalog copy and a separate fixed 74x32 visual action, 48dp touch target. */
internal class NativeMarketCard(context: Context, private val theme: MainUiTheme, open: () -> Unit, acquire: () -> Unit) : LinearLayout(context) {
    private val title = MainUiViews.text(context, "", 16f, theme.text, true).apply { setSingleLine(true); ellipsize = TextUtils.TruncateAt.END }
    private val description = MainUiViews.text(context, "", 13f, theme.secondaryText).apply { setSingleLine(true); ellipsize = TextUtils.TruncateAt.END }
    private val metadata = MainUiViews.text(context, "", 12f, theme.secondaryText).apply { setSingleLine(true); ellipsize = TextUtils.TruncateAt.END }
    val action = MainUiViews.action(context, "", theme, false, acquire).apply {
        textSize = 13f; setSingleLine(true); setPadding(0, 0, 0, 0)
        minWidth = 0; minimumWidth = 0; stateListAnimator = null; elevation = 0f
    }
    init {
        orientation = HORIZONTAL; gravity = Gravity.CENTER_VERTICAL; isBaselineAligned = false
        minimumHeight = context.dp(92)
        setPadding(context.dp(16), context.dp(14), context.dp(16), context.dp(14))
        background = rounded(theme.surface, context.dp(24f), theme.outline)
        addView(MainUiViews.column(context).apply {
            addView(title)
            addView(description, LayoutParams(-1, -2).apply { topMargin = context.dp(3) })
            addView(metadata, LayoutParams(-1, -2).apply { topMargin = context.dp(6) })
            importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS
        }, LayoutParams(0, -2, 1f))
        addView(action, LayoutParams(context.dp(74), context.dp(48)).apply { marginStart = context.dp(12) })
        isFocusable = true; setOnClickListener { if (isEnabled) open() }
    }
    fun bind(pack: NativeMarketPack, installed: NativeStyle?, known: Boolean, blocked: Boolean, supported: Boolean) {
        val copy = MainUiCopy()
        title.text = pack.name; description.text = pack.description
        metadata.text = listOfNotNull(pack.author.takeIf(String::isNotBlank)?.let { "@$it" },
            pack.downloads?.let { copy.text("下载 $it", "$it downloads") }).joinToString(" · ")
        metadata.visibility = if (metadata.text.isEmpty()) GONE else VISIBLE
        action.text = when { blocked -> copy.text("处理中…", "Working…"); installed?.active == true -> copy.text("使用中", "Current"); installed != null -> copy.text("已安装", "Installed"); else -> copy.text("获取", "Get") }
        action.contentDescription = "${action.text}, ${pack.name}"
        val selected = installed != null
        action.setTextColor(if (selected) onAccentColor(theme.accent) else theme.accent)
        action.background = InsetDrawable(rounded(if (selected) theme.accent else Color.TRANSPARENT, context.dp(16f),
            (theme.accent and 0xffffff) or 0x5c000000), 0, context.dp(8), 0, context.dp(8))
        action.isEnabled = known && !blocked && installed?.active != true && supported
        isEnabled = !blocked
        contentDescription = listOf(pack.name, pack.description, metadata.text.toString(), action.text.toString()).filter(String::isNotBlank).joinToString(", ")
    }
}
