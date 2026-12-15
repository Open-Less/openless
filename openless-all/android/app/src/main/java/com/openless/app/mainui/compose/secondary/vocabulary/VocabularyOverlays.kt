package com.openless.app.mainui.compose.secondary.vocabulary

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.*
import androidx.compose.ui.unit.dp
import com.openless.app.mainui.compose.designsystem.OpenLessTheme
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

@Composable
internal fun WordButton(
    label: String, enabled: Boolean, click: () -> Unit, glyph: String? = null,
    danger: Boolean = false, icon: (@Composable (Color) -> Unit)? = null,
) {
    val t = OpenLessTheme.tokens
    val ink = when {
        !enabled -> t.colors.disabledContent
        danger -> t.colors.error
        else -> t.colors.contentPrimary
    }
    Box(Modifier.size(t.spacing.touchTarget).clickable(enabled, role = Role.Button, onClick = click)
        .semantics { contentDescription = label }, contentAlignment = Alignment.Center) {
        Box(Modifier.size(if (icon == null) WordGeometry.circle else t.spacing.touchTarget)
            .background(if (enabled) t.colors.surfaceElevated else t.colors.disabledContainer, t.shapes.pill),
            contentAlignment = Alignment.Center) {
            if (icon != null) icon(ink) else BasicText(glyph.orEmpty(), Modifier.clearAndSetSemantics {},
                style = t.typography.title.copy(color = ink))
        }
    }
}

@Composable
internal fun BoxScope.VocabularyOverlays(
    state: VocabularySecondaryState, motion: WordMotion, send: (VocabularyAction) -> Unit,
    onEvent: (VocabularyEvent) -> Unit,
) {
    val t = OpenLessTheme.tokens
    val layoutDirection = LocalLayoutDirection.current
    val dispatch by rememberUpdatedState(onEvent)
    val panel = state.panel
    val open = panel != VocabularyPanel.None
    // Retain only the outgoing visual, never its actions or focus, for reverse travel.
    var retained by remember { mutableStateOf<VocabularySecondaryState?>(null) }
    val shown = if (open) state else retained
    val travel = remember(motion) { Animatable(0f) }
    val dim = remember(motion) { Animatable(0f) }
    SideEffect { if (open) retained = state }
    LaunchedEffect(panel, motion) {
        if (motion.reduced) {
            if (!open) retained = null
            return@LaunchedEffect
        }
        val menu = shown?.panel == VocabularyPanel.Menu
        if (open) travel.snapTo(0f)
        val backdrop = launch { dim.animateTo(if (open) 1f else 0f, tween(motion.dim)) }
        val duration = when {
            menu && open -> motion.menuIn
            menu -> motion.menuOut
            open -> motion.sheetIn
            else -> motion.sheetOut
        }
        travel.animateTo(if (open) 1f else 0f, tween(duration, easing = WordGeometry.settle))
        backdrop.join()
        if (!open) retained = null
    }
    if (shown != null && (open || !motion.reduced)) {
        val menu = shown.panel == VocabularyPanel.Menu
        val enabled = open && !state.locked
        val shade = if (t.colors.canvas.luminance() < .5f) .44f else .28f
        Box(Modifier.matchParentSize().graphicsLayer { alpha = motion.overlayProgress(open, dim.value) }
            .background(if (menu) Color.Transparent else Color.Black.copy(alpha = shade))
            .then(if (open) Modifier.clickable(enabled = enabled, role = Role.Button) {
                send(VocabularyAction.Cancel)
            } else Modifier)
            .clearAndSetSemantics { invisibleToUser() })
        val placement = if (menu) Modifier.align(Alignment.TopEnd)
            .padding(horizontal = t.spacing.page).padding(top = t.spacing.statusBar + WordGeometry.menuTop, bottom = 60.dp)
            .width(WordGeometry.menuWidth).graphicsLayer {
                val p = motion.overlayProgress(open, travel.value)
                val anchor = WordGeometry.circle.toPx() / 2f
                val x = anchor / size.width.coerceAtLeast(1f)
                transformOrigin = TransformOrigin(if (layoutDirection == androidx.compose.ui.unit.LayoutDirection.Rtl) x else 1f - x,
                    anchor / size.height.coerceAtLeast(1f))
                scaleX = 2f * x + (1f - 2f * x) * p
                scaleY = 1f - (1f - p) * (1f - 2f * anchor / size.height.coerceAtLeast(1f))
                alpha = p
            } else Modifier.align(Alignment.BottomCenter).fillMaxWidth().imePadding()
            .padding(top = t.spacing.statusBar + t.spacing.section)
            .graphicsLayer { translationY = (1f - motion.overlayProgress(open, travel.value)) * size.height * 1.04f }
        Box(placement.then(if (open) Modifier.semantics { paneTitle = when (panel) {
            VocabularyPanel.Menu -> "Vocabulary menu"
            VocabularyPanel.Add -> "Add word"
            else -> "Confirm deletion"
        } } else Modifier.clearAndSetSemantics { invisibleToUser() })) {
            key(shown.panel) {
                when (shown.panel) {
                    VocabularyPanel.Menu -> Column(Modifier.fillMaxWidth().background(t.colors.surfaceElevated, t.shapes.card)
                        .verticalScroll(rememberScrollState()).padding(WordGeometry.menuInset), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                        Option("Select words", enabled && shown.visible.isNotEmpty()) { send(VocabularyAction.Select) }
                        Option(if (shown.pending == null) "Sync to keyboard" else "Syncing…",
                            enabled && shown.words.isNotEmpty()) { send(VocabularyAction.Sync) }
                        Spacer(Modifier.fillMaxWidth().height(1.dp).background(t.colors.divider))
                        Option("Clear dictionary", enabled && shown.words.isNotEmpty(), danger = true) { send(VocabularyAction.Clear) }
                        Option("Cancel", enabled) { send(VocabularyAction.Cancel) }
                    }
                    VocabularyPanel.Add -> AddSheet(shown, enabled, send)
                    VocabularyPanel.Clear, VocabularyPanel.DeleteSelected -> {
                        val count = if (shown.panel == VocabularyPanel.Clear) shown.words.size else shown.selected.size
                        Column(Modifier.verticalScroll(rememberScrollState()).padding(t.spacing.page),
                            verticalArrangement = Arrangement.spacedBy(WordGeometry.gap)) {
                            Column(Modifier.fillMaxWidth().background(t.colors.surfaceElevated, t.shapes.card),
                                horizontalAlignment = Alignment.CenterHorizontally) {
                                BasicText(if (shown.panel == VocabularyPanel.Clear) "Clear entire dictionary?" else "Delete selection?",
                                    Modifier.padding(t.spacing.card), style = t.typography.headline)
                                Option(if (shown.pending == null) "Delete ($count)" else "Deleting…", enabled, danger = true) {
                                    send(VocabularyAction.Confirm)
                                }
                            }
                            Box(Modifier.background(t.colors.surfaceElevated, t.shapes.card)) {
                                Option("Cancel", enabled) { send(VocabularyAction.Cancel) }
                            }
                        }
                    }
                    VocabularyPanel.None -> Unit
                }
            }
        }
    }
    state.toast?.let { toast ->
        key(toast) {
            val undo = toast.notice == VocabularyNotice.Deleted
            val currentMotion by rememberUpdatedState(motion)
            val progress = remember { Animatable(if (motion.reduced) 1f else 0f) }
            var exiting by remember { mutableStateOf(false) }
            LaunchedEffect(motion.reduced) {
                if (motion.reduced) progress.snapTo(if (exiting) 0f else 1f)
                else if (!exiting) progress.animateTo(1f, tween(motion.toastIn, easing = WordGeometry.settle))
            }
            LaunchedEffect(toast) {
                delay(if (undo) 4500L else 2200L)
                exiting = true
                // A reduced-motion snap can cancel the animation child, never the expiry owner.
                if (!currentMotion.reduced) {
                    launch { progress.animateTo(0f, tween(currentMotion.sheetOut)) }.join()
                }
                dispatch(VocabularyEvent.Expire(toast))
            }
            Row(Modifier.align(Alignment.TopCenter).padding(horizontal = t.spacing.page)
                .padding(top = t.spacing.statusBar + WordGeometry.toastTop).heightIn(min = WordGeometry.toastHeight)
                .graphicsLayer {
                    val pose = motion.overlayProgress(!exiting, progress.value)
                    alpha = pose
                    translationY = (pose - 1f) * WordGeometry.toastDrop.toPx()
                }.background(t.colors.contentPrimary, t.shapes.pill).padding(horizontal = t.spacing.card)
                .testTag("vocabulary.toast").semantics { liveRegion = LiveRegionMode.Polite },
                verticalAlignment = Alignment.CenterVertically) {
                BasicText(toast.notice.label, Modifier.weight(1f, fill = false), style = t.typography.footnote.copy(color = t.colors.canvas))
                if (undo) BasicText("Undo", Modifier.clickable(role = Role.Button) { send(VocabularyAction.Undo) }
                    .padding(t.spacing.card), style = t.typography.headline.copy(color = t.colors.canvas))
            }
        }
    }
}

@Composable
private fun Option(label: String, enabled: Boolean, danger: Boolean = false, click: () -> Unit) {
    val t = OpenLessTheme.tokens
    Box(Modifier.fillMaxWidth().heightIn(min = t.spacing.touchTarget)
        .clickable(enabled, role = Role.Button, onClick = click), contentAlignment = Alignment.Center) {
        BasicText(label, style = t.typography.body.copy(color = when {
            !enabled -> t.colors.disabledContent
            danger -> t.colors.error
            else -> t.colors.contentPrimary
        }))
    }
}

@Composable
private fun AddSheet(state: VocabularySecondaryState, enabled: Boolean, send: (VocabularyAction) -> Unit) {
    val t = OpenLessTheme.tokens
    val focus = remember { FocusRequester() }
    // Exit retains this composition. A new Add scope can also arrive within one frame.
    LaunchedEffect(enabled, state.scope) { if (enabled) focus.requestFocus() }
    Column(Modifier.fillMaxWidth().background(t.colors.surfaceMuted,
        RoundedCornerShape(topStart = WordGeometry.sheetRadius, topEnd = WordGeometry.sheetRadius))
        .verticalScroll(rememberScrollState()).padding(horizontal = WordGeometry.sheetSide)
        .padding(top = t.spacing.card, bottom = WordGeometry.sheetBottom),
        verticalArrangement = Arrangement.spacedBy(t.spacing.card)) {
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.SpaceBetween) {
            WordButton("Close", enabled, { send(VocabularyAction.Cancel) }, glyph = "×")
            BasicText("Add word", style = t.typography.headline)
            WordButton(if (state.pending == null) "Confirm" else "Saving", enabled && state.canSubmit,
                { send(VocabularyAction.Submit) }, glyph = if (state.pending == null) "✓" else "…")
        }
        Row(Modifier.fillMaxWidth().heightIn(min = WordGeometry.inputHeight).background(t.colors.surfaceElevated, t.shapes.pill)
            .padding(horizontal = WordGeometry.sheetSide), verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(WordGeometry.gap)) {
            BasicTextField(state.draft, { send(VocabularyAction.Edit(it)) },
                Modifier.weight(1f).focusRequester(focus).testTag("vocabulary.input").semantics {
                    contentDescription = "New word, up to 20 characters"
                    if (state.duplicate) error(VocabularyNotice.Duplicate.label)
                }, enabled = enabled, singleLine = true, textStyle = t.typography.body,
                decorationBox = { inner ->
                    Box {
                        if (state.draft.isEmpty()) BasicText("Chinese or English", style = t.typography.caption)
                        inner()
                    }
                })
            BasicText("${state.draft.length}/$WordLimit", style = t.typography.caption)
        }
        BasicText(when {
            state.duplicate -> VocabularyNotice.Duplicate.label
            state.atCapacity -> "Dictionary is full"
            else -> ""
        }, Modifier.heightIn(min = 16.dp), style = t.typography.footnote.copy(color = t.colors.error))
    }
}
