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
import androidx.compose.foundation.clickable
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
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.positionInRoot
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.*
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.openless.app.mainui.compose.designsystem.OpenLessTheme
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.round
import com.openless.app.mainui.compose.designsystem.OpenLessOverlayPage
import com.openless.app.mainui.compose.designsystem.deletionTrack
import com.openless.app.mainui.compose.designsystem.mochi.OpenLessSwitch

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
fun VocabularySecondary(
    state: VocabularySecondaryState,
    onEvent: (VocabularyEvent) -> Unit,
) = VocabularySecondaryContent(state, onEvent, shareAvailable = false, syncAvailable = false)

@Composable
internal fun VocabularySecondaryContent(
    state: VocabularySecondaryState,
    onEvent: (VocabularyEvent) -> Unit,
    shareAvailable: Boolean,
    syncAvailable: Boolean,
) {
    val t = OpenLessTheme.tokens
    val motion = remember(t.motion.reduced) { WordMotion(t.motion.reduced) }
    val dispatch by rememberUpdatedState(onEvent)
    val send: (VocabularyAction) -> Unit = { dispatch(state.input(it)) }
    val modal = state.panel != VocabularyPanel.None
    var anchor by remember { mutableStateOf<IntOffset?>(null) }
    // Once mounted, the fork handles Menu Back. Keep a fallback while the anchor is unmeasured.
    val menuOwnsBack = state.panel == VocabularyPanel.Menu && anchor != null
    VocabularyBack(!state.locked && !menuOwnsBack && (modal || state.selecting)) { send(VocabularyAction.Cancel) }
    val enabled = !state.locked && !modal
    val animatedSlide by animateFloatAsState(if (state.selecting) 1f else 0f,
        tween(motion.selection, easing = WordGeometry.settle), label = "selection")
    val slide = motion.selectionProgress(state.selecting, animatedSlide)
    val addFocus = remember { FocusRequester() }
    val deleteFocus = remember { FocusRequester() }
    var previous by remember { mutableStateOf(state.panel) }
    LaunchedEffect(state.panel) {
        if (!modal && !state.locked) {
            if (previous == VocabularyPanel.DeleteSelected && state.selecting) deleteFocus.requestFocus()
            if (previous == VocabularyPanel.Add && !state.selecting) addFocus.requestFocus()
        }
        previous = state.panel
    }
    OpenLessOverlayPage(kind = state.panel.overlay, modifier = Modifier.background(t.colors.canvas),
        floating = { VocabularyOverlays(state, anchor, send, onEvent, syncAvailable) }) {
        Box(Modifier.fillMaxSize().then(if (modal) Modifier.semantics(mergeDescendants = true) {
            invisibleToUser()
        } else Modifier)) {
            Column(Modifier.fillMaxSize().padding(horizontal = t.spacing.page)) {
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
                        WordButton("Add word", enabled, { send(VocabularyAction.Add) }, glyph = "+",
                            modifier = Modifier.focusRequester(addFocus))
                        Spacer(Modifier.size(t.spacing.touchTarget).onGloballyPositioned {
                            anchor = it.positionInRoot().round()
                        })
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
                    WordButton(
                        if (shareAvailable) "Share selected with keyboard" else "Share selected with keyboard (unavailable)",
                        active && shareAvailable,
                        { send(VocabularyAction.Share) },
                    ) {
                        GalleryIcon(it, trash = false)
                    }
                    Box(Modifier.weight(1f).heightIn(min = t.spacing.touchTarget).background(t.colors.surfaceElevated, t.shapes.pill)
                        .semantics { liveRegion = LiveRegionMode.Polite }, contentAlignment = Alignment.Center) {
                        BasicText("${state.selected.size} selected", style = t.typography.callout.copy(textAlign = TextAlign.Center))
                    }
                    WordButton("Delete selected", active, { send(VocabularyAction.Delete) }, danger = true,
                        modifier = Modifier.focusRequester(deleteFocus)) {
                        GalleryIcon(it, trash = true)
                    }
                }
            }
        }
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
    // Keep only departing rows already measured in this viewport. Shrinking thousands of
    // offscreen slots to zero would defeat LazyColumn and repeatedly compose the entire dictionary.
    val exits = remember(removal) {
        if (removal == null) emptyMap() else list.layoutInfo.visibleItemsInfo
            .mapNotNull { it.key as? String }.filter { it in removal.departing }
            .mapIndexed { index, id -> id to index }.toMap()
    }
    val rows = remember(state.words, removal, motion, exits) {
        if (removal == null || motion.reduced) state.visible else removal.before.filter {
            it.visible && (it.id !in removal.request.ids || it.id in exits)
        }
    }
    val clock = remember(removal, motion) { Animatable(0f) }
    val dispatch by rememberUpdatedState(onEvent)
    LaunchedEffect(removal, motion) {
        if (removal == null) return@LaunchedEffect
        val duration = motion.end(exits.size)
        if (duration > 0 && exits.isNotEmpty()) {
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
            val index = exits[word.id]
            val checked = word.id in state.selected
            val action = if (state.selecting) Modifier.toggleable(checked, enabled = selecting, role = Role.Checkbox) {
                dispatch(state.input(VocabularyAction.Toggle(word.id)))
            }.semantics { selected = checked } else Modifier.clickable(
                enabled = enabled && !state.locked,
                onClick = { dispatch(state.input(VocabularyAction.EditWord(word))) },
            ).semantics { contentDescription = "Edit ${word.phrase}" }
            val exit = if (index == null) Modifier else Modifier.deletionTrack(
                motion.deletion, index, exits.size, clock.asState(),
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
                    modifier = Modifier.weight(1f),
                    style = t.typography.body.copy(color = if (checked) t.colors.onAccentContainer else t.colors.contentPrimary))
                if (!state.selecting) {
                    OpenLessSwitch(
                        checked = word.enabled,
                        enabled = enabled && !state.locked,
                        modifier = Modifier.semantics {
                            contentDescription = if (word.enabled) "Disable ${word.phrase}" else "Enable ${word.phrase}"
                            stateDescription = if (word.enabled) "Enabled" else "Disabled"
                        },
                        onCheckedChange = { next ->
                            if (next != word.enabled) {
                                dispatch(state.input(VocabularyAction.ToggleEnabled(word.id, next)))
                            }
                        },
                    )
                }
            }
        }
    }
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
