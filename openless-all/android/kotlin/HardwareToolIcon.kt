package com.openless.app

import android.content.Context
import android.graphics.Canvas
import android.graphics.Paint
import android.view.View

/** Shared 24-unit viewport for the physical keyboard capsule. */
internal class HardwareToolIcon(context: Context, private val icon: Icon) : View(context) {
    enum class Icon { KEYBOARD, LANGUAGE, MICROPHONE, EMOJI }
    var pinyin = true
        set(value) { field = value; invalidate() }
    private val chinese = if (icon == Icon.LANGUAGE) floatArrayOf(
        2f, 7f, 8f, 7f, 5f, 2f, 5f, 21f, 5f, 21f, 3f, 20f, 2f, 15f, 8f, 12f,
        11f, 2f, 13f, 6f, 19f, 2f, 17f, 6f, 9f, 6f, 21f, 6f,
        9f, 13f, 22f, 13f, 12f, 6f, 12f, 16f, 12f, 16f, 9f, 22f, 18f, 6f, 18f, 22f
    ) else null
    private val english = if (icon == Icon.LANGUAGE) floatArrayOf(
        2f, 5f, 22f, 5f, 8f, 2f, 8f, 8f, 16f, 2f, 16f, 8f,
        5f, 15f, 5f, 10f, 5f, 10f, 19f, 10f, 19f, 10f, 19f, 15f,
        2f, 15f, 22f, 15f, 12f, 8f, 12f, 15f, 12f, 15f, 9f, 19f,
        9f, 19f, 3f, 22f, 12f, 15f, 16f, 19f, 16f, 19f, 21f, 22f
    ) else null
    private val ink = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        color = 0xff263344.toInt()
        strokeWidth = 1.8f
        strokeCap = Paint.Cap.ROUND
        style = Paint.Style.STROKE
    }
    override fun onDraw(canvas: Canvas) = with(canvas) {
        val scale = minOf(width, height) / 40f
        save()
        translate(width / 2f - scale * 12, height / 2f - scale * 12)
        scale(scale, scale)
        when (icon) {
            Icon.KEYBOARD -> {
                drawRoundRect(1.5f, 4f, 22.5f, 20f, 3f, 3f, ink)
                for (x in 6..18 step 3) for (y in 8..11 step 3) drawPoint(x.toFloat(), y.toFloat(), ink)
                drawLine(7f, 15.5f, 17f, 15.5f, ink)
            }
            Icon.LANGUAGE -> {
                drawLines(requireNotNull(if (pinyin) chinese else english), ink)
            }
            Icon.MICROPHONE -> {
                drawRoundRect(8.5f, 2f, 15.5f, 14f, 3.5f, 3.5f, ink)
                drawArc(5f, 3.5f, 19f, 17.5f, 0f, 180f, false, ink)
                drawLine(12f, 18f, 12f, 22f, ink)
                drawLine(9f, 22f, 15f, 22f, ink)
            }
            Icon.EMOJI -> {
                drawCircle(12f, 12f, 9.5f, ink)
                drawPoint(9f, 10f, ink)
                drawPoint(15f, 10f, ink)
                drawArc(7f, 7f, 17f, 17f, 30f, 120f, false, ink)
            }
        }
        restore()
    }
}
