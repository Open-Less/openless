package com.openless.app

internal object ImeKeyGeometry {
    /** Font task: mirror of Harmony ImeMetrics.keyFontScale (20/22/24/26 ->
     *  0.82/1.0/1.09/1.18, clamped [0.8,1.2]); unknown -> 1.0. */
    fun keyFontScale(size: Int): Float = when (size) {
        20 -> 0.82f; 22 -> 1.0f; 24 -> 1.09f; 26 -> 1.18f; else -> 1.0f
    }.coerceIn(0.8f, 1.2f)

    const val TILE_GAP_DP = 12
    const val PREEDIT_SP = 15f
    const val EXPANDED_SP = 19f

    fun tilePitch(width: Int, height: Int, maxSide: Int, gap: Int) =
        minOf(maxSide + gap, width / 4, height / 2).coerceAtLeast(1)

    // Round shared row boundaries before applying the symmetric inset.
    fun rowTop(start: Int, scale: Float) = (start * scale).toInt() + inset(scale)
    fun rowHeight(start: Int, height: Int, scale: Float) =
        ((start + height) * scale).toInt() - (start * scale).toInt() - 2 * inset(scale)
    private fun inset(scale: Float) = (8 * scale + .5f).toInt()

    // Translate a left-aligned glyph origin (or baseline) to center its visible ink.
    fun inkOrigin(size: Int, low: Int, high: Int) = (size - low - high) / 2f
    fun punctuationBaseline(height: Int, top: Int, bottom: Int, density: Float) =
        inkOrigin(height, top, bottom) + 4f * density

    fun drawPunctuation(view: android.widget.TextView, canvas: android.graphics.Canvas): Boolean {
        val mark = view.text.toString()
        if (mark != "，" && mark != "。") return false
        val paint = view.paint
        val bounds = android.graphics.Rect()
        paint.getTextBounds(mark, 0, 1, bounds)
        if (bounds.isEmpty) return false
        paint.color = view.currentTextColor
        canvas.drawText(mark, inkOrigin(view.width, bounds.left, bounds.right),
            punctuationBaseline(view.height, bounds.top, bounds.bottom, view.resources.displayMetrics.density), paint)
        return true
    }
}
