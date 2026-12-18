package com.openless.app.mainui.compose.designsystem.mochi

import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.pager.PagerState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.changedToUp
import androidx.compose.ui.input.pointer.motionEventSpy
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import kotlin.math.abs
import kotlin.math.roundToInt
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import ui.feice.mochi.basic.MochiCarousel
import ui.feice.mochi.basic.MochiPageControl
import ui.feice.mochi.basic.MochiPageControlColors
import ui.feice.mochi.basic.MochiPageControlDefaults
import ui.feice.mochi.icons.MochiLucide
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
private class PageRequest {
    var index: Int? = null
    var multiplePointers = false
}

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
        modifier = modifier.height(targetHeight).motionEventSpy {
            // Compose can filter a second pointer out of this control's hit path.
            request.multiplePointers = it.pointerCount > 1
        }.pointerInput(state, count, rtl) {
            val pitch = MochiPageControlDefaults.Pitch.toPx()
            val activeWidth = MochiPageControlDefaults.ActiveWidth.toPx()
            val dotSize = MochiPageControlDefaults.DotSize.toPx()
            awaitEachGesture {
                val down = awaitFirstDown(pass = PointerEventPass.Initial)
                val bounds = Rect(0f, 0f, size.width.toFloat(), size.height.toFloat())
                if (request.multiplePointers || currentEvent.changes.size != 1 || down.position !in bounds) return@awaitEachGesture
                request.index = null
                awaitPointerEvent(PointerEventPass.Final)
                if (down.isConsumed) return@awaitEachGesture
                var scrubbing = false
                while (true) {
                    val change = awaitPointerEvent(PointerEventPass.Initial).changes.singleOrNull() ?: break
                    if (request.multiplePointers || change.id != down.id || change.isConsumed || change.position !in bounds) break
                    // On Main the fork's inner handler has run, but the enclosing scroll
                    // has not. A consumed move is a scrub even before the index changes.
                    awaitPointerEvent(PointerEventPass.Main)
                    val consumedByFork = change.isConsumed
                    awaitPointerEvent(PointerEventPass.Final)
                    val moved = (change.position - down.position).getDistance() > viewConfiguration.touchSlop
                    if (!change.pressed) {
                        if (!change.changedToUp()) break
                        val target = if (scrubbing) request.index else {
                            if (moved) break
                            if (count <= 0) break
                            // The fork reports relative taps; product dots are absolute.
                            val dx = (down.position.x - size.width / 2f) * if (rtl) -1 else 1
                            val position = (state.currentPage + state.currentPageOffsetFraction)
                                .takeUnless(Float::isNaN) ?: 0f
                            val activePage = position.roundToInt().coerceIn(0, count - 1)
                            val visible = minOf(count, MochiPageControlDefaults.MaxVisible)
                            val windowStart = if (count <= visible) 0f
                                else (position - (visible - 1) / 2f)
                                    .coerceIn(0f, (count - visible).toFloat())
                            val activeDx = (activePage - windowStart - (visible - 1) / 2f) * pitch
                            val activeT = (1f - abs(activePage - position)).coerceIn(0f, 1f)
                            val activeHalfWidth = (dotSize + (activeWidth - dotSize) * activeT) * 0.5f
                            if (abs(dx - activeDx) <= activeHalfWidth) activePage
                            else (dx / pitch + count / 2f).toInt().coerceIn(0, count - 1)
                        }
                        if (target != null) select(target)
                        break
                    }
                    if (consumedByFork) scrubbing = true
                    else if (change.isConsumed || moved || scrubbing) break
                }
            }
        },
    )
}

// The measuring probes and the visible keyboard share one asset index. Never
// retain the Activity or let a cancelled preload mark the index as ready.
private val posterIconLoad = Mutex()
private var posterIconsReady by mutableStateOf(false)

@Composable
fun PosterGlyph(name: String, size: Dp, tint: Color) {
    if (!posterIconsReady) {
        val context = LocalContext.current.applicationContext
        LaunchedEffect(context) {
            posterIconLoad.withLock {
                if (!posterIconsReady) {
                    MochiLucide.preload(context)
                    posterIconsReady = true
                }
            }
        }
        Spacer(Modifier.size(size))
        return
    }
    MochiLucideIcon(name = name, tint = tint, size = size, contentDescription = null)
}
