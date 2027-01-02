package com.openless.app.mainui.components

import android.content.Context
import android.graphics.Color
import android.graphics.drawable.GradientDrawable
import android.graphics.drawable.LayerDrawable
import android.view.View

/** Root decoration only: content fades under the floating controls, including the navigation inset. */
class NativeBottomChrome(context: Context, theme: MainUiTheme) : View(context) {
    init {
        importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO
        updateTheme(theme)
        isClickable = false
        isFocusable = false
    }
    fun updateTheme(theme: MainUiTheme) {
        background = GradientDrawable(GradientDrawable.Orientation.TOP_BOTTOM, intArrayOf(
            theme.canvas and 0x00ffffff, (theme.canvas and 0x00ffffff) or (224 shl 24), theme.canvas
        ))
    }
}

/** Frosted-look same-window backing, not a blur of the foreground glyphs. */
internal fun dockGlass(context: Context, theme: MainUiTheme, radius: Float = context.dp(31f)): LayerDrawable {
    val dark = Color.red(theme.canvas) < 64
    val material = GradientDrawable(GradientDrawable.Orientation.TOP_BOTTOM, if (dark)
        intArrayOf(0xeb1c1c1e.toInt(), 0xeb1c1c1e.toInt()) else
        intArrayOf(0xd9ffffff.toInt(), 0xb3f8f8ff.toInt())).apply { cornerRadius = radius }
    val sheen = GradientDrawable(GradientDrawable.Orientation.TL_BR,
        intArrayOf(if (dark) Color.TRANSPARENT else 0x57ffffff, Color.TRANSPARENT)).apply {
        cornerRadius = radius
        gradientType = GradientDrawable.RADIAL_GRADIENT
        setGradientCenter(0.15f, 0.03f)
        gradientRadius = context.dp(160f)
        setStroke(1, if (dark) 0x44ffffff else 0xc7ffffff.toInt())
    }
    return LayerDrawable(arrayOf(material, sheen))
}
