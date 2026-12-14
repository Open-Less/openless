package com.openless.app.mainui.compose.secondary.vocabulary

import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.ui.unit.dp

/** P03/P04 full viewport coordinates, including the product status-bar inset. */
internal object WordGeometry {
    val sheetRadius = 28.dp
    val sheetSide = 18.dp
    val sheetBottom = 34.dp
    val inputHeight = 52.dp
    val circle = 44.dp
    val menuWidth = 224.dp
    val menuTop = 6.dp
    val menuInset = 8.dp
    val toastTop = 56.dp
    val toastHeight = 40.dp
    val toastDrop = 8.dp
    val barSide = 14.dp
    val barBottom = 22.dp
    val barHeight = 52.dp
    val gap = 10.dp
    val rowHeight = 54.dp
    val cardRadius = 22.dp
    val ring = 24.dp
    val settle = CubicBezierEasing(.32f, .72f, 0f, 1f)
}

internal class WordMotion(val reduced: Boolean) {
    // Reduced motion must not wait for an animation coroutine, even on the first frame.
    fun overlayProgress(open: Boolean, animated: Float): Float = when {
        !reduced -> animated
        open -> 1f
        else -> 0f
    }

    fun selectionProgress(selecting: Boolean, animated: Float): Float =
        overlayProgress(open = selecting, animated = animated)

    fun duration(ms: Int) = if (reduced) 0 else ms
    val menuIn = duration(380)
    val menuOut = duration(270)
    val sheetIn = duration(340)
    val sheetOut = duration(150)
    val dim = duration(260)
    val toastIn = duration(260)
    val selection = duration(280)
    val lift = duration(620)
    val release = duration(360)
    val collapse = duration(340)
    // Bound stagger to one viewport even when a large dictionary is cleared.
    fun delay(index: Int) = duration(index.coerceIn(0, 12) * 26)
    fun end(count: Int) = delay(count - 1) + release + collapse
    fun peel(ms: Float, index: Int) = progress(ms, delay(index), lift)
    fun reflow(ms: Float, count: Int) = WordGeometry.settle.transform(
        progress(ms, delay(count - 1) + release, collapse),
    )

    private fun progress(ms: Float, start: Int, length: Int): Float =
        if (reduced || !ms.isFinite()) 1f else ((ms - start) / length).coerceIn(0f, 1f)
}
