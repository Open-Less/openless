package com.openless.app.mainui.components

import android.content.Context
import android.graphics.Canvas
import android.graphics.ColorFilter
import android.graphics.Paint
import android.graphics.PixelFormat
import android.graphics.drawable.Drawable

/** 36dp color disk, 3dp surface gap, 2dp accent rim; the touch target stays 48dp. */
internal class NativeAccentSwatchDrawable(context: Context, private val accent: Int,
    private val surface: Int, private val selected: Boolean
) : Drawable() {
    private val density = context.resources.displayMetrics.density
    private val paint = Paint(Paint.ANTI_ALIAS_FLAG)
    override fun draw(canvas: Canvas) {
        val x = bounds.exactCenterX(); val y = bounds.exactCenterY()
        val radius = minOf(18f * density, minOf(bounds.width(), bounds.height()) / 2f - 5f * density)
        if (selected) {
            paint.color = accent; canvas.drawCircle(x, y, radius + 5f * density, paint)
            paint.color = surface; canvas.drawCircle(x, y, radius + 3f * density, paint)
        }
        paint.color = accent; canvas.drawCircle(x, y, radius, paint)
    }
    override fun setAlpha(alpha: Int) { paint.alpha = alpha; invalidateSelf() }
    override fun setColorFilter(filter: ColorFilter?) { paint.colorFilter = filter; invalidateSelf() }
    @Deprecated("Deprecated in Android") override fun getOpacity() = PixelFormat.TRANSLUCENT
}
