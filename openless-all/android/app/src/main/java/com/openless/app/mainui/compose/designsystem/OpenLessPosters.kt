package com.openless.app.mainui.compose.designsystem

import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.focusable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.pager.PagerState
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.key.*
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.layout.SubcomposeLayout
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.*
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.openless.app.R
import com.openless.app.mainui.compose.designsystem.mochi.PosterCarousel
import com.openless.app.mainui.compose.designsystem.mochi.PosterPageControl

@Composable
internal fun OpenLessBrandBar(modifier: Modifier = Modifier) {
    val tokens = OpenLessTheme.tokens
    Row(
        modifier.fillMaxWidth().heightIn(min = tokens.spacing.navigationBar)
            .semantics(mergeDescendants = true) { heading() }.padding(horizontal = 2.dp),
        horizontalArrangement = Arrangement.spacedBy(10.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        PosterMark(Modifier.size(32.dp))
        BasicText("OpenLess", style = tokens.typography.title.copy(
            fontSize = 21.sp, fontWeight = FontWeight.Bold, letterSpacing = (-0.525).sp,
        ))
    }
}

@Composable
internal fun PosterMark(modifier: Modifier) {
    val shape = RoundedCornerShape(25)
    Image(painterResource(R.drawable.ol_poster_brand), null,
        modifier.background(Color.White, shape).border(0.5.dp, Color.Black.copy(alpha = 0.08f), shape))
}

internal data class PosterCopy(val title: String, val subtitle: String, val illustration: String)

/** One saveable pager owns drag, direct selection, copy and the single footer control. */
@Composable
internal fun OpenLessPosters(
    copy: List<PosterCopy>,
    modifier: Modifier,
    stageModifier: Modifier,
    pagesModifier: Modifier,
    scene: @Composable (index: Int, wave: Int?) -> Unit,
) {
    val tokens = OpenLessTheme.tokens
    val pager = rememberPagerState { copy.size }
    val current = pager.currentPage
    var replay by remember { mutableIntStateOf(0) }
    val select: (Int) -> Unit = { index ->
        if (index == pager.currentPage) replay++
        pager.requestScrollToPage(index)
    }
    var focused by remember { mutableStateOf(false) }
    Column(modifier.fillMaxWidth().clip(tokens.shapes.card).background(tokens.colors.surface)
        .border(1.dp, tokens.colors.outline, tokens.shapes.card)) {
        val focus = if (focused) Modifier.border(2.dp, tokens.colors.focusIndicator) else Modifier
        val stage = stageModifier.fillMaxWidth().then(focus).onFocusChanged { focused = it.isFocused }
            .semantics {
                contentDescription = copy[current].illustration
                stateDescription = "${current + 1} / ${copy.size} · ${copy[current].title}"
            }
            .clickable(role = Role.Button, onClickLabel = "下一张画报") {
                select((pager.currentPage + 1) % copy.size)
            }
        PosterStage(pager, stage, if (tokens.motion.reduced) null else replay, scene)
        BoxWithConstraints(Modifier.fillMaxWidth().padding(start = 18.dp, end = 18.dp, top = 15.dp, bottom = 17.dp)) {
            if (maxWidth < 248.dp || LocalDensity.current.fontScale > 1.3f) {
                Column(horizontalAlignment = Alignment.End) {
                    Captions(copy, current, Modifier.fillMaxWidth())
                    PageChoices(pager, copy, pagesModifier, select)
                }
            } else {
                Row(verticalAlignment = Alignment.Bottom, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    Captions(copy, current, Modifier.weight(1f))
                    PageChoices(pager, copy, pagesModifier, select)
                }
            }
        }
    }
}

/** Measure noninteractive art at the real width before laying out the lazy carousel.
 * Unplaced probes never animate, receive input or contribute accessibility nodes. */
@Composable
private fun PosterStage(
    pager: PagerState,
    modifier: Modifier,
    wave: Int?,
    scene: @Composable (Int, Int?) -> Unit,
) {
    SubcomposeLayout(modifier) { constraints ->
        val width = constraints.maxWidth
        val natural = Constraints.fixedWidth(width)
        val tallest = (0 until pager.pageCount).maxOf { index ->
            subcompose(index) {
                Box(Modifier.fillMaxWidth().clearAndSetSemantics { }) { scene(index, null) }
            }.single().measure(natural).height
        }
        val height = maxOf(224.dp.roundToPx(), tallest)
        val stageHeight = height.toDp()
        val carousel = subcompose("stage") {
            PosterCarousel(pager, stageHeight, Modifier.fillMaxWidth()) { index ->
                Box(Modifier.fillMaxSize().clearAndSetSemantics { }) {
                    scene(index, wave.takeIf { pager.settledPage == index })
                }
            }
        }.single().measure(Constraints.fixed(width, height))
        layout(width, height) { carousel.placeRelative(0, 0) }
    }
}

@Composable
private fun Captions(copy: List<PosterCopy>, current: Int, modifier: Modifier) {
    val tokens = OpenLessTheme.tokens
    Layout(modifier = modifier.semantics(mergeDescendants = true) { liveRegion = LiveRegionMode.Polite }, content = {
        copy.forEach { item ->
            Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                BasicText(item.title, style = tokens.typography.headline.copy(
                    fontSize = 18.sp, lineHeight = 22.5.sp, fontWeight = FontWeight(650), letterSpacing = (-0.36).sp,
                ))
                BasicText(item.subtitle, style = tokens.typography.footnote.copy(
                    color = tokens.colors.contentSecondary, lineHeight = 17.55.sp,
                ))
            }
        }
    }) { measurables, constraints ->
        val captions = measurables.map { it.measure(constraints) }
        layout(constraints.maxWidth, captions.maxOf { it.height }) {
            captions[current].placeRelative(0, 0)
        }
    }
}

@Composable
private fun PageChoices(pager: PagerState, copy: List<PosterCopy>, modifier: Modifier, select: (Int) -> Unit) {
    val tokens = OpenLessTheme.tokens
    Box(modifier) {
        PosterPageControl(
            state = pager,
            modifier = Modifier.clearAndSetSemantics { },
            targetHeight = tokens.spacing.touchTarget,
            active = tokens.colors.contentPrimary,
            inactive = tokens.colors.contentTertiary,
            track = tokens.colors.surfaceMuted,
            onSelect = select,
        )
        // The library draws and handles touch. These focus targets add no pointer
        // recognizers and no second set of dots to its single-canvas indicator.
        Row(Modifier.matchParentSize().selectableGroup()) {
            copy.forEachIndexed { index, item ->
                var focused by remember { mutableStateOf(false) }
                var armed by remember { mutableStateOf<Key?>(null) }
                val outline = if (focused) tokens.colors.focusIndicator else Color.Transparent
                Spacer(Modifier.weight(1f).fillMaxHeight().border(2.dp, outline, tokens.shapes.control)
                    .semantics {
                        role = Role.Tab
                        contentDescription = item.title
                        selected = pager.currentPage == index
                        onClick { select(index); true }
                    }
                    .onFocusChanged { focused = it.isFocused; if (!focused) armed = null }
                    .onKeyEvent { event ->
                        when (event.key) {
                            Key.Enter, Key.NumPadEnter, Key.Spacebar, Key.DirectionCenter -> {
                                if (event.type == KeyEventType.KeyDown && event.nativeKeyEvent.repeatCount == 0) armed = event.key
                                if (event.type == KeyEventType.KeyUp && armed == event.key) {
                                    armed = null
                                    if (!event.nativeKeyEvent.isCanceled) select(index)
                                }
                                true
                            }
                            else -> false
                        }
                    }.focusable())
            }
        }
    }
}
