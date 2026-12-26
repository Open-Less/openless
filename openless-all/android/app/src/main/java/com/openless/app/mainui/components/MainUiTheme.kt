package com.openless.app.mainui.components

import android.content.Context
import android.content.res.Configuration
import android.graphics.Color
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.graphics.drawable.RippleDrawable
import android.content.res.ColorStateList
import android.util.TypedValue
import kotlin.math.pow
import kotlin.math.roundToInt

data class MainUiTheme(
    val canvas: Int,
    val surface: Int,
    val text: Int,
    val secondaryText: Int,
    val accent: Int,
    val accentSoft: Int,
    val outline: Int,
    val danger: Int
) {
    /** Pure black at night; only the light canvas receives the accent-tinted sky. */
    fun canvasDrawable(context: Context): android.graphics.drawable.Drawable {
        val plain = context.getSharedPreferences("openless_main_appearance", Context.MODE_PRIVATE)
            .getString("canvas", "sky") == "plain"
        if (canvas == Color.BLACK || plain) return android.graphics.drawable.ColorDrawable(canvas)
        fun blend(amount: Float): Int = Color.rgb(
            (Color.red(canvas) * (1 - amount) + Color.red(accent) * amount).roundToInt(),
            (Color.green(canvas) * (1 - amount) + Color.green(accent) * amount).roundToInt(),
            (Color.blue(canvas) * (1 - amount) + Color.blue(accent) * amount).roundToInt())
        return GradientDrawable(GradientDrawable.Orientation.TL_BR,
            intArrayOf(blend(0.25f), blend(0.07f), canvas, blend(0.13f)))
    }

    companion object {
        fun light() = MainUiTheme(
            Color.rgb(236, 238, 242), Color.rgb(248, 249, 251), Color.rgb(24, 24, 27),
            Color.rgb(82, 82, 91), Color.rgb(43, 94, 237), Color.rgb(233, 239, 254),
            Color.rgb(228, 228, 231), Color.rgb(185, 28, 28)
        )

        fun dark() = MainUiTheme(
            Color.BLACK, Color.rgb(28, 28, 30), Color.rgb(244, 244, 245),
            Color.rgb(180, 180, 189), Color.rgb(112, 158, 255), Color.rgb(37, 49, 75),
            Color.rgb(63, 63, 70), Color.rgb(255, 135, 135)
        )

        fun appearance(context: Context, mode: String): MainUiTheme {
            val base = when (mode) { "light" -> light(); "dark" -> dark(); else -> from(context) }
            val prefs = context.getSharedPreferences("openless_main_appearance", Context.MODE_PRIVATE)
            val accent = runCatching { Color.parseColor(prefs.getString("accent", "#2B5EED")) }.getOrDefault(base.accent)
            return base.copy(accent = accent, accentSoft = (accent and 0x00ffffff) or 0x22000000,
                canvas = if (base.canvas == Color.BLACK) base.canvas else if (prefs.getString("canvas", "sky") == "plain") Color.rgb(245, 245, 247) else Color.rgb(235, 243, 252))
        }

        fun from(context: Context): MainUiTheme =
            if (context.resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK ==
                Configuration.UI_MODE_NIGHT_YES) dark() else light()
    }
}

object MainUiSpace {
    const val PAGE = 16
    const val SECTION = 24
    const val CARD = 16
    const val CARD_RADIUS = 24
    const val CONTROL_RADIUS = 12
    const val TOUCH_MIN = 48
    const val DOCK_HEIGHT = 56
    const val DOCK_GAP = 10
    const val DOCK_BOTTOM_GAP = 10
    const val DOCK_CLEARANCE = DOCK_HEIGHT + DOCK_BOTTOM_GAP + 16
}

fun Context.dp(value: Int): Int =
    TypedValue.applyDimension(TypedValue.COMPLEX_UNIT_DIP, value.toFloat(), resources.displayMetrics).roundToInt()

fun Context.dp(value: Float): Float =
    TypedValue.applyDimension(TypedValue.COMPLEX_UNIT_DIP, value, resources.displayMetrics)

internal fun rounded(fill: Int, radiusPx: Float, stroke: Int? = null): GradientDrawable =
    GradientDrawable().apply {
        shape = GradientDrawable.RECTANGLE
        setColor(fill)
        cornerRadius = radiusPx
        if (stroke != null) setStroke(1, stroke)
    }

internal fun ripple(fill: Int, radiusPx: Float, stroke: Int?, tint: Int): RippleDrawable =
    RippleDrawable(
        ColorStateList.valueOf((tint and 0x00ffffff) or 0x22000000),
        rounded(fill, radiusPx, stroke), rounded(Color.WHITE, radiusPx)
    )

/** Pick native button text with the stronger opaque sRGB contrast, API 21-safe. */
internal fun onAccentColor(fill: Int): Int {
    fun channel(value: Int): Double {
        val srgb = value / 255.0
        return if (srgb <= 0.04045) srgb / 12.92 else ((srgb + 0.055) / 1.055).pow(2.4)
    }
    val luminance = 0.2126 * channel(Color.red(fill)) +
        0.7152 * channel(Color.green(fill)) + 0.0722 * channel(Color.blue(fill))
    val blackContrast = (luminance + 0.05) / 0.05
    val whiteContrast = 1.05 / (luminance + 0.05)
    return if (blackContrast > whiteContrast) Color.BLACK else Color.WHITE
}

internal val mediumTypeface: Typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL)
