package com.openless.app.mainui.compose.secondary.vocabulary

import androidx.activity.OnBackPressedCallback
import androidx.activity.findViewTreeOnBackPressedDispatcherOwner
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.clipPath
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.*
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.zIndex
import com.openless.app.mainui.compose.designsystem.OpenLessTheme
import kotlin.math.roundToInt

@Composable
private fun VocabularyBack(enabled: Boolean, cancel: () -> Unit) {
    if (!enabled) return
    val owner = LocalView.current.findViewTreeOnBackPressedDispatcherOwner() ?: return
    val currentCancel by rememberUpdatedState(cancel)
    DisposableEffect(owner) {
        val callback = object : OnBackPressedCallback(true) {
            override fun handleOnBackPressed() {
                if (isEnabled) currentCancel()
            }
        }
        owner.onBackPressedDispatcher.addCallback(owner, callback)
        onDispose {
            callback.isEnabled = false
            callback.remove()
        }
    }
}

/** Standalone full viewport; back is a scoped Cancel, not a navigation command. */
@Composable
fun VocabularySecondary(state: VocabularySecondaryState, onEvent: (VocabularyEvent) -> Unit) {
    val t = OpenLessTheme.tokens
    val motion = remember(t.motion.reduced) { WordMotion(t.motion.reduced) }
    val dispatch by rememberUpdatedState(onEvent)
    val send: (VocabularyAction) -> Unit = { dispatch(state.input(it)) }
    val modal = state.panel != VocabularyPanel.None
    VocabularyBack(!state.locked && (modal || state.selecting)) { send(VocabularyAction.Cancel) }
    val enabled = !state.locked && !modal
    val animatedSlide by animateFloatAsState(if (state.selecting) 1f else 0f,
        tween(motion.selection, easing = WordGeometry.settle), label = "selection")
    val slide = motion.selectionProgress(state.selecting, animatedSlide)
    Box(Modifier.fillMaxSize().background(t.colors.canvas)) {
        Box(Modifier.fillMaxSize().then(if (modal) Modifier.semantics(mergeDescendants = true) {
            invisibleToUser()
        } else Modifier)) {
            Column(Modifier.fillMaxSize().padding(horizontal = t.spacing.page).padding(top = t.spacing.statusBar)) {
                Row(Modifier.fillMaxWidth().heightIn(min = t.spacing.navigationBar), verticalAlignment = Alignment.CenterVertically) {
                    val title = when {
                        state.pending != null && !modal -> "Working…"
                        state.selecting -> "Select words"
                        else -> "Vocabulary"
                    }
                    BasicText(title, Modifier.weight(1f), style = t.typography.navTitle)
                    if (state.selecting) {
                        WordButton(if (state.allSelected) "Deselect all" else "Select all", enabled,
                            { send(VocabularyAction.SelectAll) }, glyph = if (state.allSelected) "−" else "✓")
                        WordButton("Exit selection", enabled, { send(VocabularyAction.Cancel) }, glyph = "×")
                    } else {
                        WordButton("Add word", enabled, { send(VocabularyAction.Add) }, glyph = "+")
                        WordButton("Vocabulary menu", enabled, { send(VocabularyAction.Menu) }, glyph = "⋯")
                    }
                }
                if (state.uncertain) BasicText(VocabularyNotice.Uncertain.label, style = t.typography.body)

                GalleryRows(state, motion, slide, enabled, onEvent, Modifier.weight(1f, fill = false))
            }
            if (slide > 0f || state.selecting) {
                val active = enabled && state.selecting && state.selected.isNotEmpty()
                Row(Modifier.align(Alignment.BottomCenter).fillMaxWidth()
                    .padding(horizontal = WordGeometry.barSide).padding(bottom = WordGeometry.barBottom)
                    .heightIn(min = WordGeometry.barHeight).graphicsLayer {
                        alpha = slide
                        translationY = (1f - slide) * (size.height + WordGeometry.barBottom.toPx())
                    }, horizontalArrangement = Arrangement.spacedBy(WordGeometry.gap), verticalAlignment = Alignment.CenterVertically) {
                    WordButton("Share selected with keyboard", active, { send(VocabularyAction.Share) }) {
                        GalleryIcon(it, trash = false)
                    }
                    Box(Modifier.weight(1f).heightIn(min = t.spacing.touchTarget).background(t.colors.surfaceElevated, t.shapes.pill)
                        .semantics { liveRegion = LiveRegionMode.Polite }, contentAlignment = Alignment.Center) {
                        BasicText("${state.selected.size} selected", style = t.typography.callout.copy(textAlign = TextAlign.Center))
                    }
                    WordButton("Delete selected", active, { send(VocabularyAction.Delete) }, danger = true) {
                        GalleryIcon(it, trash = true)
                    }
                }
            }
        }
        VocabularyOverlays(state, motion, send, onEvent)
    }
}

@Composable
private fun GalleryRows(
    state: VocabularySecondaryState, motion: WordMotion, slide: Float, enabled: Boolean,
    onEvent: (VocabularyEvent) -> Unit, modifier: Modifier,
) {
    val t = OpenLessTheme.tokens
    val list = rememberLazyListState()
    val removal = state.removal
    val rows = remember(state.words, removal, motion) {
        if (removal != null && !motion.reduced) removal.before.filter { it.visible } else state.visible
    }
    val clock = remember(removal, motion) { Animatable(0f) }
    val dispatch by rememberUpdatedState(onEvent)
    LaunchedEffect(removal, motion) {
        if (removal == null) return@LaunchedEffect
        val duration = motion.end(removal.departing.size)
        if (duration > 0 && removal.departing.isNotEmpty()) {
            clock.animateTo(duration.toFloat(), tween(duration, easing = LinearEasing))
        }
        dispatch(VocabularyEvent.Settled(removal))
    }
    if (rows.isEmpty()) {
        BasicText("No words", style = t.typography.body)
        return
    }
    val selecting = enabled && state.selecting
    val current by rememberUpdatedState(state)
    // Sweep from the check rail. The rest of the row remains available for normal list scrolling.
    val direction = LocalLayoutDirection.current
    val sweep = if (!selecting) Modifier else Modifier.pointerInput(state.scope, direction) {
        awaitEachGesture {
            val down = awaitFirstDown(pass = PointerEventPass.Initial)
            val x = if (direction == androidx.compose.ui.unit.LayoutDirection.Rtl) size.width - down.position.x else down.position.x
            if (x > (WordGeometry.sheetSide + WordGeometry.ring + WordGeometry.gap).toPx()) return@awaitEachGesture
            fun hit(y: Float) = list.layoutInfo.visibleItemsInfo.firstOrNull {
                y >= it.offset && y < it.offset + it.size
            }?.key as? String
            var last = hit(down.position.y) ?: return@awaitEachGesture
            val origin = current
            val check = last !in origin.selected
            down.consume()
            dispatch(origin.input(VocabularyAction.Sweep(last, last, check)))
            while (true) {
                val change = awaitPointerEvent(PointerEventPass.Initial).changes.firstOrNull { it.id == down.id } ?: break
                if (change.isConsumed || !change.pressed) break
                change.consume()
                val id = hit(change.position.y) ?: continue
                if (last != id) dispatch(origin.input(VocabularyAction.Sweep(last, id, check)))
                last = id
            }
        }
    }
    LazyColumn(modifier.fillMaxWidth().padding(bottom = t.spacing.dockClearance)
        .clip(RoundedCornerShape(WordGeometry.cardRadius)).background(t.colors.surface)
        .testTag("vocabulary.gallery").then(sweep), state = list, userScrollEnabled = enabled) {
        items(rows, key = { it.id }) { word ->
            val index = removal?.departing?.get(word.id)
            val checked = word.id in state.selected
            val action = if (state.selecting) Modifier.toggleable(checked, enabled = selecting, role = Role.Checkbox) {
                dispatch(state.input(VocabularyAction.Toggle(word.id)))
            }.semantics { selected = checked } else Modifier
            val exit = if (index == null || removal == null) Modifier else Modifier.departure(
                motion, index, removal.departing.size, clock.asState(),
            )
            Row(Modifier.fillMaxWidth().then(exit).heightIn(min = WordGeometry.rowHeight)
                .background(if (checked) t.colors.accentContainer else t.colors.surface)
                .testTag("vocabulary.gallery.${word.id}").then(action).padding(horizontal = WordGeometry.sheetSide),
                verticalAlignment = Alignment.CenterVertically) {
                if (slide > 0f) {
                    Box(Modifier.width(WordGeometry.ring * slide).height(WordGeometry.ring).graphicsLayer { alpha = slide }
                        .background(if (checked) t.colors.accent else Color.Transparent, t.shapes.pill)
                        .border(1.75.dp, if (checked) t.colors.accent else t.colors.outline, t.shapes.pill)
                        .clearAndSetSemantics {}, contentAlignment = Alignment.Center) {
                        if (checked) BasicText("✓", style = t.typography.caption.copy(color = t.colors.onAccent))
                    }
                    Spacer(Modifier.width(WordGeometry.gap * slide))
                }
                BasicText(word.phrase, maxLines = 1, overflow = TextOverflow.Ellipsis,
                    style = t.typography.body.copy(color = if (checked) t.colors.onAccentContainer else t.colors.contentPrimary))
            }
        }
    }
}

// One timeline: diagonal lift on top, then simultaneous sibling displacement and card contraction.
private fun Modifier.departure(motion: WordMotion, index: Int, count: Int, clock: State<Float>) =
    zIndex(1f).clearAndSetSemantics { invisibleToUser() }.layout { measurable, constraints ->
        val row = measurable.measure(constraints)
        val height = (row.height * (1f - motion.reflow(clock.value, count))).roundToInt()
        layout(row.width, height) { row.place(0, 0) }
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

@Composable
private fun GalleryIcon(color: Color, trash: Boolean) {
    Canvas(Modifier.size(19.dp)) {
        val u = size.width / 20f
        fun line(a: Int, b: Int, c: Int, d: Int) = drawLine(color, Offset(a * u, b * u), Offset(c * u, d * u), 1.9f * u, StrokeCap.Round)
        if (trash) {
            line(3, 5, 17, 5); line(8, 2, 12, 2); line(5, 5, 6, 18); line(6, 18, 14, 18)
            line(14, 18, 15, 5); line(9, 9, 9, 14); line(11, 9, 11, 14)
        } else {
            line(10, 2, 10, 12); line(6, 6, 10, 2); line(10, 2, 14, 6)
            line(3, 9, 3, 18); line(3, 18, 17, 18); line(17, 18, 17, 9)
        }
    }
}
