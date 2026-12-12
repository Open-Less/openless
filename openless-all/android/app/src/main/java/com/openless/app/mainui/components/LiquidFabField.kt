package com.openless.app.mainui.components

import android.content.Context
import android.graphics.BlurMaskFilter
import android.graphics.Canvas
import android.graphics.ColorMatrixColorFilter
import android.graphics.Paint
import android.graphics.RectF
import android.view.View

/** Native counterpart of #ol-lg-fab-light/dark in the authoritative HTML.
 * Blur both bodies together, THEN apply the alpha threshold (26a - 13.5), so
 * the bridge forms and separates naturally; text is rendered by a separate View.
 * A bounded software layer also works on the Android-10 acceptance phone.
 */
internal class LiquidFabField(context: Context, dark: Boolean) : View(context) {
    private val body = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        color = if (dark) 0xff242428.toInt() else 0xffffffff.toInt()
        maskFilter = BlurMaskFilter(context.dp(7.5f), BlurMaskFilter.Blur.NORMAL)
    }
    private val threshold = Paint().apply {
        colorFilter = ColorMatrixColorFilter(floatArrayOf(
            1f, 0f, 0f, 0f, 0f, 0f, 1f, 0f, 0f, 0f,
            0f, 0f, 1f, 0f, 0f, 0f, 0f, 0f, 26f, -13.5f * 255f))
    }
    private val rim = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        color = if (dark) 0x2effffff else 0x210f172a
        style = Paint.Style.STROKE; strokeWidth = context.dp(0.85f)
    }
    private val flyer = RectF()
    private var settled = false
    init {
        setLayerType(LAYER_TYPE_SOFTWARE, null)
        alpha = if (dark) 0.94f else 0.92f
        importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO
    }
    fun frame(panelWidth: Int, panelHeight: Int, bottomOffset: Float, settled: Boolean) {
        val right = width - context.dp(14f); val bottom = height - context.dp(14f)
        flyer.set(right - panelWidth, bottom - bottomOffset - panelHeight, right, bottom - bottomOffset)
        this.settled = settled
        invalidate()
    }
    override fun onDraw(canvas: Canvas) {
        val save = canvas.saveLayer(0f, 0f, width.toFloat(), height.toFloat(), threshold)
        val radius = context.dp(28f)
        canvas.drawCircle(width - context.dp(14f) - radius, height - context.dp(14f) - radius, radius, body)
        canvas.drawRoundRect(flyer, radius, radius, body)
        canvas.restoreToCount(save)
        if (settled) canvas.drawRoundRect(flyer, radius, radius, rim)
    }
}
