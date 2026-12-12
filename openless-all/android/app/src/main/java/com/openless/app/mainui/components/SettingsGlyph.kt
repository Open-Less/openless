package com.openless.app.mainui.components

import android.graphics.Canvas
import android.graphics.ColorFilter
import android.graphics.Paint
import android.graphics.Path
import android.graphics.PixelFormat
import android.graphics.drawable.Drawable

/** Small monochrome foreground glyphs over the separately tinted settings tiles. */
enum class SettingsGlyph { PERSON, APPEARANCE, WAVE, KEYBOARD, SHIELD, SLIDERS, LEAF, SPARKLE, UNKNOWN, CHEVRON, TRANSLATE, INFO, SEARCH, COPY, TRASH, CLOSE, SHARE, PENCIL, GRID, CLOCK, DRAG, PLUS, BADGE_PLUS, CHECK, REFRESH }

internal class SettingsGlyphDrawable(private val glyph: SettingsGlyph, color: Int, lineWidth: Float = 2f) : Drawable() {
    private val paint = Paint(Paint.ANTI_ALIAS_FLAG).apply { this.color = color; strokeWidth = lineWidth; strokeCap = Paint.Cap.ROUND; strokeJoin = Paint.Join.ROUND }
    private val shield = Path().apply { moveTo(12f, 2f); lineTo(21f, 6f); lineTo(20f, 14f); quadTo(18f, 19f, 12f, 22f); quadTo(6f, 19f, 4f, 14f); lineTo(3f, 6f); close() }
    private val leaf = Path().apply { moveTo(5f, 18f); quadTo(1f, 7f, 20f, 4f); quadTo(20f, 18f, 5f, 18f); close() }
    private val sparkle = Path().apply {
        moveTo(12f, 2f); quadTo(14f, 10f, 22f, 12f); quadTo(14f, 14f, 12f, 22f)
        quadTo(10f, 14f, 2f, 12f); quadTo(10f, 10f, 12f, 2f); close()
    }
    override fun draw(canvas: Canvas) {
        val save = canvas.save()
        canvas.translate(bounds.left.toFloat(), bounds.top.toFloat())
        canvas.scale(bounds.width()/24f, bounds.height()/24f)
        when (glyph) {
            SettingsGlyph.REFRESH -> {
                paint.style = Paint.Style.STROKE
                canvas.drawArc(4f, 4f, 20f, 20f, 35f, 295f, false, paint)
                canvas.drawLine(19f, 3f, 19f, 9f, paint); canvas.drawLine(13f, 9f, 19f, 9f, paint)
                paint.style = Paint.Style.FILL
            }
            SettingsGlyph.CHECK -> { canvas.drawLine(5f, 12f, 10f, 17f, paint); canvas.drawLine(10f, 17f, 19f, 7f, paint) }
            SettingsGlyph.PENCIL -> {
                paint.style = Paint.Style.STROKE
                canvas.drawPath(Path().apply { moveTo(15.5f, 5.5f); lineTo(18.5f, 8.5f); lineTo(8.5f, 18.5f); lineTo(4.5f, 19.5f); lineTo(5.5f, 15.5f); close() }, paint)
                paint.style = Paint.Style.FILL
            }
            SettingsGlyph.GRID -> {
                paint.style = Paint.Style.STROKE
                for (x in listOf(4f, 13.2f)) for (y in listOf(4f, 13.2f)) canvas.drawRoundRect(x, y, x + 6.8f, y + 6.8f, 1.8f, 1.8f, paint)
                paint.style = Paint.Style.FILL
            }
            SettingsGlyph.CLOCK -> {
                paint.style = Paint.Style.STROKE; canvas.drawCircle(12f, 12f, 8.5f, paint); paint.style = Paint.Style.FILL
                canvas.drawLine(12f, 7.5f, 12f, 12.3f, paint); canvas.drawLine(12f, 12.3f, 15.2f, 14.2f, paint)
            }
            SettingsGlyph.DRAG -> for (y in listOf(7f, 12f, 17f)) canvas.drawLine(4f, y, 20f, y, paint)
            SettingsGlyph.BADGE_PLUS -> {
                canvas.drawLine(4f, 7f, 13f, 7f, paint); canvas.drawLine(4f, 12f, 11f, 12f, paint); canvas.drawLine(4f, 17f, 9f, 17f, paint)
                canvas.drawLine(17f, 11f, 17f, 17f, paint); canvas.drawLine(14f, 14f, 20f, 14f, paint)
            }
            SettingsGlyph.PLUS -> { canvas.drawLine(5f, 12f, 19f, 12f, paint); canvas.drawLine(12f, 5f, 12f, 19f, paint) }
            SettingsGlyph.PERSON -> { canvas.drawCircle(12f, 7f, 4f, paint); canvas.drawRoundRect(4f, 13f, 20f, 22f, 4f, 4f, paint) }
            SettingsGlyph.APPEARANCE -> {
                canvas.drawArc(2f,2f,22f,22f,-90f,180f,true,paint)
                paint.style = Paint.Style.STROKE; canvas.drawCircle(12f,12f,9f,paint); paint.style = Paint.Style.FILL
            }
            SettingsGlyph.WAVE -> for (i in 0..4) {
                val x = 4f + i*4; val h = if (i == 2) 8f else if (i % 2 == 1) 5f else 3f
                canvas.drawLine(x,12f-h,x,12f+h,paint)
            }
            SettingsGlyph.KEYBOARD -> {
                paint.style = Paint.Style.STROKE; canvas.drawRoundRect(2f,4f,22f,20f,4f,4f,paint); paint.style = Paint.Style.FILL
                for (i in 0..3) for (j in 0..1) canvas.drawCircle(6f+i*4,8f+j*4,0.9f,paint)
                canvas.drawLine(8f,16f,16f,16f,paint)
            }
            SettingsGlyph.SHIELD -> {
                paint.style = Paint.Style.STROKE; canvas.drawPath(shield,paint); paint.style = Paint.Style.FILL
                canvas.drawLine(8f,12f,11f,15f,paint); canvas.drawLine(11f,15f,16f,9f,paint)
            }
            SettingsGlyph.SHARE -> {
                paint.style = Paint.Style.STROKE
                canvas.drawLine(7f, 12f, 17f, 6f, paint)
                canvas.drawLine(7f, 12f, 17f, 18f, paint)
                canvas.drawCircle(5f, 12f, 3f, paint)
                canvas.drawCircle(19f, 5f, 3f, paint)
                canvas.drawCircle(19f, 19f, 3f, paint)
                paint.style = Paint.Style.FILL
            }
            SettingsGlyph.CHEVRON -> {
                canvas.drawLine(9f, 5f, 16f, 12f, paint)
                canvas.drawLine(16f, 12f, 9f, 19f, paint)
            }
            SettingsGlyph.LEAF -> {
                paint.style = Paint.Style.STROKE; canvas.drawPath(leaf, paint); paint.style = Paint.Style.FILL
                canvas.drawLine(3f, 21f, 14f, 11f, paint)
            }
            SettingsGlyph.SPARKLE -> {
                paint.style = Paint.Style.STROKE; canvas.drawPath(sparkle, paint); paint.style = Paint.Style.FILL
            }
            SettingsGlyph.UNKNOWN -> {
                paint.style = Paint.Style.STROKE; canvas.drawCircle(12f, 12f, 8f, paint); paint.style = Paint.Style.FILL
                canvas.drawCircle(12f, 12f, 1.5f, paint)
            }
            SettingsGlyph.TRANSLATE -> {
                paint.style = Paint.Style.STROKE
                canvas.drawPath(Path().apply {
                    moveTo(4f, 6.5f); quadTo(4f, 4.5f, 6f, 4.5f); lineTo(18f, 4.5f); quadTo(20f, 4.5f, 20f, 6.5f)
                    lineTo(20f, 14.5f); quadTo(20f, 16.5f, 18f, 16.5f); lineTo(11f, 16.5f); lineTo(7f, 19.5f); lineTo(7f, 16.5f)
                    lineTo(6f, 16.5f); quadTo(4f, 16.5f, 4f, 14.5f); close()
                }, paint)
                canvas.drawLine(8.5f, 9.2f, 15.5f, 9.2f, paint); canvas.drawLine(12f, 7.5f, 12f, 9.2f, paint)
                canvas.drawPath(Path().apply { moveTo(10f, 9.2f); cubicTo(10.5f, 11.6f, 12.1f, 13.2f, 14.2f, 14f) }, paint)
                canvas.drawPath(Path().apply { moveTo(14f, 9.2f); cubicTo(13.4f, 11.4f, 11.8f, 13f, 9.5f, 13.8f) }, paint)
                paint.style = Paint.Style.FILL
            }
            SettingsGlyph.INFO -> {
                paint.style = Paint.Style.STROKE; canvas.drawCircle(12f, 12f, 9f, paint); paint.style = Paint.Style.FILL
                canvas.drawCircle(12f, 7f, 1f, paint)
                canvas.drawLine(12f, 11f, 12f, 17f, paint)
            }
            SettingsGlyph.CLOSE -> {
                canvas.drawLine(5f, 5f, 19f, 19f, paint)
                canvas.drawLine(19f, 5f, 5f, 19f, paint)
            }
            SettingsGlyph.COPY -> {
                paint.style = Paint.Style.STROKE
                canvas.drawRoundRect(8f, 7f, 21f, 22f, 2f, 2f, paint)
                canvas.drawLine(4f, 17f, 4f, 3f, paint); canvas.drawLine(4f, 3f, 17f, 3f, paint)
                paint.style = Paint.Style.FILL
            }
            SettingsGlyph.TRASH -> {
                paint.style = Paint.Style.STROKE
                canvas.drawLine(4f, 6f, 20f, 6f, paint)
                canvas.drawRoundRect(6f, 6f, 18f, 22f, 2f, 2f, paint)
                canvas.drawLine(9f, 2f, 15f, 2f, paint)
                canvas.drawLine(10f, 10f, 10f, 18f, paint); canvas.drawLine(14f, 10f, 14f, 18f, paint)
                paint.style = Paint.Style.FILL
            }
            SettingsGlyph.SEARCH -> {
                paint.style = Paint.Style.STROKE; canvas.drawCircle(10f, 10f, 6f, paint); paint.style = Paint.Style.FILL
                canvas.drawLine(15f, 15f, 21f, 21f, paint)
            }
            SettingsGlyph.SLIDERS -> for (i in 0..2) {
                val y=5f+i*7; canvas.drawLine(3f,y,21f,y,paint); canvas.drawCircle(if (i%2==0) 8f else 16f,y,3f,paint)
            }
        }
        canvas.restoreToCount(save)
    }
    override fun setAlpha(alpha: Int) { paint.alpha = alpha }
    override fun setColorFilter(colorFilter: ColorFilter?) { paint.colorFilter = colorFilter }
    @Deprecated("Deprecated by Android") override fun getOpacity() = PixelFormat.TRANSLUCENT
}
