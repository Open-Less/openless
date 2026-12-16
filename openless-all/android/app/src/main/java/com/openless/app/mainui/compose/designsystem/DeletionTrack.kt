package com.openless.app.mainui.compose.designsystem

import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.runtime.State
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.clipPath
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.layout
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.invisibleToUser
import androidx.compose.ui.zIndex
import kotlin.math.roundToInt

/** Time is shared by every slot. At half travel the diagonal has cleared the bottom edge. */
internal class DeletionMotion(private val reduced: Boolean) {
    private val settle = CubicBezierEasing(.32f, .72f, 0f, 1f)
    private val lift = 620
    private val collapse = 340
    private val release = maxOf(360, lift / 2 + 1)
    fun delay(index: Int) = if (reduced) 0 else index.coerceIn(0, 12) * 26
    fun end(count: Int) = if (reduced || count <= 0) 0 else delay(count - 1) + release + collapse
    fun peel(ms: Float, index: Int) = progress(ms, delay(index), lift)
    fun reflow(ms: Float, count: Int) = settle.transform(progress(ms, delay(count - 1) + release, collapse))

    private fun progress(ms: Float, start: Int, length: Int) =
        if (reduced || !ms.isFinite()) 1f else ((ms - start) / length).coerceIn(0f, 1f)
}

/** Stable keyed siblings move by the exact measured loss of height (including any inner gap).
 * Clip outside the translated layer too, so adjacent rows can never paint through each other.
 * Draw the actual subtree, not a bitmap or a reconstruction of hidden/semantic content. */
internal fun Modifier.deletionTrack(motion: DeletionMotion, index: Int, count: Int, clock: State<Float>) =
    zIndex(1f).clearAndSetSemantics { invisibleToUser() }.clipToBounds().layout { measurable, constraints ->
        val row = measurable.measure(constraints)
        val height = (row.height * (1f - motion.reflow(clock.value, count))).roundToInt()
        layout(row.width, height.coerceAtLeast(constraints.minHeight)) { row.place(0, 0) }
    }.graphicsLayer {
        val p = motion.peel(clock.value, index)
        translationX = size.width * .08f * p
        translationY = -size.height * .5f * p
        alpha = 1f - p
    }.drawWithContent {
        val edge = 2f * motion.peel(clock.value, index)
        val w = size.width
        val h = size.height
        val mask = Path().apply {
            moveTo((edge - 1f) * w, 0f)
            lineTo(w, 0f)
            lineTo(w, (2f - edge) * h)
            close()
        }
        clipPath(mask) { this@drawWithContent.drawContent() }
    }
