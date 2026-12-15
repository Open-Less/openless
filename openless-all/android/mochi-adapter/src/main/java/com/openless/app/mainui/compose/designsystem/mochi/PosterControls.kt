package com.openless.app.mainui.compose.designsystem.mochi

import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.pager.PagerState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.changedToUp
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import ui.feice.mochi.basic.MochiCarousel
import ui.feice.mochi.basic.MochiPageControl
import ui.feice.mochi.basic.MochiPageControlColors
import ui.feice.mochi.basic.MochiPageControlDefaults
import ui.feice.mochi.icons.MochiLucideIcon

@Composable
fun PosterCarousel(state: PagerState, height: Dp, modifier: Modifier, scene: @Composable (Int) -> Unit) {
    MochiCarousel(
        pageCount = state.pageCount,
        height = height,
        modifier = modifier,
        state = state,
        peek = 0.dp,
        spacing = 0.dp,
        cornerRadius = 0.dp,
        showPageControl = false,
        content = scene,
    )
}

// The fork reports relative half-strip taps and absolute scrubs on Main. Hold a scrub
// until a real release; a synthetic up on cancellation must never commit a page.
private class PageRequest { var index: Int? = null }

@Composable
fun PosterPageControl(
    state: PagerState,
    modifier: Modifier,
    targetHeight: Dp,
    active: Color,
    inactive: Color,
    track: Color,
    onSelect: (Int) -> Unit,
) {
    val request = remember(state) { PageRequest() }
    val select by rememberUpdatedState(onSelect)
    val rtl = LocalLayoutDirection.current == LayoutDirection.Rtl
    val count = state.pageCount
    MochiPageControl(
        pageCount = count,
        position = { state.currentPage + state.currentPageOffsetFraction },
        onPageSelect = { request.index = it },
        colors = MochiPageControlColors(active, inactive, track),
        modifier = modifier.height(targetHeight).pointerInput(state, count, rtl) {
            val pitch = MochiPageControlDefaults.Pitch.toPx()
            awaitEachGesture {
                val down = awaitFirstDown(pass = PointerEventPass.Initial)
                request.index = null
                var scrubbed = false
                while (true) {
                    val change = awaitPointerEvent(PointerEventPass.Initial).changes.singleOrNull() ?: break
                    if (change.id != down.id || change.isConsumed) break
                    val p = change.position
                    if (p.x !in 0f..size.width.toFloat() || p.y !in 0f..size.height.toFloat()) break
                    val released = change.changedToUp()
                    awaitPointerEvent(PointerEventPass.Final)
                    if (!change.pressed) {
                        if (!released || change.isConsumed) break
                        val proposed = request.index
                        if (scrubbed && proposed != null) {
                            select(proposed)
                        } else if ((p - down.position).getDistance() <= viewConfiguration.touchSlop) {
                            // A tap on a nonadjacent dot must jump directly. In the middle
                            // the fork may emit no request at all at the first/last page.
                            val dx = (down.position.x - size.width / 2f) * if (rtl) -1 else 1
                            val hit = (dx / pitch + count / 2f).toInt().coerceIn(0, count - 1)
                            select(proposed?.takeIf { it == hit } ?: hit)
                        }
                        break
                    }
                    if (request.index != null) scrubbed = true
                    if (!scrubbed && (change.isConsumed || (p - down.position).getDistance() > viewConfiguration.touchSlop)) break
                }
            }
        },
    )
}

@Composable
fun PosterGlyph(name: String, size: Dp, tint: Color) {
    MochiLucideIcon(name = name, tint = tint, size = size, contentDescription = null)
}
