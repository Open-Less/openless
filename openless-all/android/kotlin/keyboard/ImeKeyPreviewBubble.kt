package com.openless.app

import android.content.Context
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.Path
import android.graphics.RectF
import android.graphics.Typeface
import android.view.View

internal class ImeKeyPreviewBubble(
    context: Context,
    private val palette: ImePalette,
    private val panelWidth: () -> Int,
    private val displayTypeface: () -> Typeface,
) : View(context) {
    private var glyph: String = ""
    private var accentHighlight: Boolean = false
    private val bgPaint = Paint(Paint.ANTI_ALIAS_FLAG)
    private val borderPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        style = Paint.Style.STROKE
    }
    private val textPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        textAlign = Paint.Align.CENTER
        typeface = Typeface.DEFAULT_BOLD
    }
    private val rect = RectF()
    private val outline = Path()

    init {
        isClickable = false
        importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO
        elevation = 20f
    }

    fun show(value: String, accented: Boolean) {
        glyph = value
        accentHighlight = accented
        invalidate()
    }

    override fun onDraw(canvas: Canvas) {
        val scale = (panelWidth() / 1080f).coerceAtLeast(0.1f)
        val pad = 0.5f
        val radius: Float
        if (accentHighlight) {
            // Swipe-up preview: clean horizontal rectangle matching long-press choiceBubble style (single item).
            val boxHeight = minOf(92f * scale, height - 2f * pad).coerceAtLeast(1f)
            val bottom = (height - 40f * scale).coerceAtMost(height - pad).coerceAtLeast(pad + boxHeight)
            rect.set(pad, bottom - boxHeight, width - pad, bottom)
            radius = 11f * resources.displayMetrics.density
        } else {
            // Key-press preview: white, slightly tall near-square box with the display glyph.
            val boxWidth = minOf(128f * scale, width - 2f * pad).coerceAtLeast(1f)
            val boxHeight = minOf(140f * scale, height - 2f * pad).coerceAtLeast(1f)
            val cx = width / 2f
            rect.set(cx - boxWidth / 2f, pad, cx + boxWidth / 2f, pad + boxHeight)
            radius = kotlin.math.round(18f * scale)
        }
        outline.reset()
        outline.addRoundRect(rect, radius, radius, Path.Direction.CW)
        bgPaint.color = if (accentHighlight) palette.accent else Color.WHITE
        canvas.drawPath(outline, bgPaint)
        borderPaint.color = if (accentHighlight) palette.separator else 0x1F000000
        borderPaint.strokeWidth = 1f
        if (!accentHighlight) canvas.drawPath(outline, borderPaint)

        textPaint.typeface=displayTypeface()
        textPaint.color = if (accentHighlight) palette.surface else 0xFF111111.toInt()
        textPaint.textSize = when {
            glyph.length > 1 -> 44f
            glyph.firstOrNull()?.isLowerCase() == true -> 82f
            glyph.firstOrNull()?.isDigit() == true -> 70f
            else -> 78f
        } * scale
        val fm = textPaint.fontMetrics
        val baseline = rect.centerY() - (fm.ascent + fm.descent) / 2f
        canvas.drawText(glyph, rect.centerX(), baseline, textPaint)
    }
}
