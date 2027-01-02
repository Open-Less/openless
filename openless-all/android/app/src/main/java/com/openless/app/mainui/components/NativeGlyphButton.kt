package com.openless.app.mainui.components

import android.content.Context
import android.graphics.Canvas
import android.widget.Button

/** Fixed native Button semantics, no font or inherited inset/elevation in its icon geometry. */
internal class NativeGlyphButton(context: Context, glyph: SettingsGlyph, label: String,
    theme: MainUiTheme, color: Int = theme.text, action: () -> Unit
) : Button(context) {
    private val icon = SettingsGlyphDrawable(glyph, color)
    init {
        contentDescription = label; text = ""
        minimumWidth = context.dp(48); minWidth = context.dp(48)
        minimumHeight = context.dp(48); minHeight = context.dp(48)
        setPadding(0, 0, 0, 0)
        stateListAnimator = null; elevation = 0f; translationZ = 0f
        background = dockGlass(context, theme, context.dp(24f))
        setOnClickListener { if (isEnabled) action() }
    }
    override fun onDraw(canvas: Canvas) {
        val size = context.dp(20)
        icon.setBounds((width - size) / 2, (height - size) / 2, (width + size) / 2, (height + size) / 2)
        icon.alpha = if (isEnabled) 255 else 90
        icon.draw(canvas)
    }
}
