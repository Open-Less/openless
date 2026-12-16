package com.openless.app.mainui.compose.designsystem

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.key.*
import androidx.compose.ui.semantics.*
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import com.openless.app.mainui.compose.designsystem.mochi.OverlayChoice
import com.openless.app.mainui.compose.designsystem.mochi.OverlayDropdown
import com.openless.app.mainui.compose.designsystem.mochi.OverlaySheet
import com.openless.app.mainui.compose.designsystem.mochi.OverlayToast
import kotlinx.coroutines.delay

@Composable
internal fun OpenLessSheet(kind: OpenLessOverlay, busy: Boolean, onDismiss: () -> Unit,
                           content: @Composable (Boolean) -> Unit) {
    val visible = kind == OpenLessOverlay.LightInput || kind == OpenLessOverlay.Configuration
    // Preserve the detent through a normal close; change it only for a different presentation.
    var last by remember { mutableStateOf(OpenLessOverlay.LightInput) }
    if (visible) SideEffect { last = kind }
    val configuration = (if (visible) kind else last) == OpenLessOverlay.Configuration
    key(configuration) {
        OverlaySheet(visible, configuration, busy, OpenLessTheme.tokens.colors.surfaceMuted, onDismiss, content)
    }
}

internal data class MenuAction(val label: String, val enabled: Boolean, val destructive: Boolean = false)

/** The measured toolbar slot is in root (physical) coordinates. The menu itself is never a list child. */
@Composable
internal fun OpenLessCornerMenu(
    anchor: IntOffset,
    label: String,
    expanded: Boolean,
    enabled: Boolean,
    actions: List<MenuAction>,
    onExpandedChange: (Boolean) -> Unit,
    onChoice: (Int) -> Unit,
) {
    val t = OpenLessTheme.tokens
    val target = remember { FocusRequester() }
    val available = actions.indices.filter { actions[it].enabled }
    var cursor by remember(expanded, actions) { mutableIntStateOf(-1) }
    // MenuEngine.select calls onItemClick *then* requests close. Selection has already
    // replaced this panel (or locked it); never turn that second callback into Cancel.
    var chosen by remember(expanded, enabled, actions) { mutableStateOf(false) }
    fun choose(index: Int) {
        if (!enabled || !expanded || chosen || index !in available) return
        chosen = true
        onChoice(index)
    }
    fun change(open: Boolean) {
        if (enabled && !chosen && open != expanded) onExpandedChange(open)
    }
    fun activate() {
        if (expanded && cursor in available) choose(cursor) else change(!expanded)
    }
    val state = OpenLessComponentState(enabled = enabled, stateDescription = actions.getOrNull(cursor)?.label)
    val button = Modifier.absoluteOffset { anchor }.size(t.spacing.touchTarget).focusRequester(target)
        .onPreviewKeyEvent { e ->
            if (!enabled || !expanded) return@onPreviewKeyEvent false
            val step = when (e.key) {
                Key.DirectionUp, Key.DirectionLeft -> -1
                Key.DirectionDown, Key.DirectionRight -> 1
                Key.Tab -> if (e.isShiftPressed) -1 else 1
                Key.Escape -> {
                    if (e.type == KeyEventType.KeyDown && e.nativeKeyEvent.repeatCount == 0) change(false)
                    return@onPreviewKeyEvent true
                }
                else -> return@onPreviewKeyEvent false
            }
            if (e.type == KeyEventType.KeyDown && available.isNotEmpty()) {
                val index = available.indexOf(cursor)
                cursor = if (index < 0 && step < 0) available.last()
                    else available[(index + step + available.size) % available.size]
            }
            true
        }.actionTarget(state, label, t.shapes.pill, ::activate)
    OverlayDropdown(
        expanded, enabled, actions.map { OverlayChoice(it.label, it.enabled, it.destructive) }, cursor,
        t.colors.surfaceElevated, t.colors.contentPrimary, t.colors.error, 224.dp, button,
        onExpandedChange = ::change,
        onChoice = ::choose,
    ) {
        BasicText("⋯", Modifier.clearAndSetSemantics {}, style = t.typography.title.copy(
            color = if (enabled) t.colors.contentPrimary else t.colors.disabledContent))
    }
    // Restore the anchor after a cancelled Clear prompt, but never steal initial page focus.
    var restore by remember { mutableStateOf(false) }
    LaunchedEffect(expanded, enabled) {
        if (enabled && (expanded || restore)) {
            target.requestFocus()
            restore = expanded
        }
    }
}

internal fun noticeLifetime(hasUndo: Boolean) = if (hasUndo) 4500L else 2200L

/** Identity controls replacement and expiry, independent of text, animation policy and callback updates. */
@Composable
internal fun OpenLessTopNotice(
    event: Any?,
    message: String,
    modifier: Modifier = Modifier,
    onUndo: (() -> Unit)? = null,
    onExpired: () -> Unit,
) {
    val t = OpenLessTheme.tokens
    val expire by rememberUpdatedState(onExpired)
    val currentEvent by rememberUpdatedState(event)
    val motion = t.motion
    val progress = remember(event) { Animatable(if (motion.reduced) 1f else 0f) }
    LaunchedEffect(event, motion.reduced) {
        if (event != null) {
            if (motion.reduced) progress.snapTo(1f)
            else progress.animateTo(1f, tween(260, easing = CubicBezierEasing(.2f, .9f, .3f, 1.1f)))
        }
    }
    LaunchedEffect(event) {
        if (event == null) return@LaunchedEffect
        delay(noticeLifetime(onUndo != null))
        if (currentEvent === event) expire()
    }
    val inset = modifier.windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Top + WindowInsetsSides.Horizontal))
    val enter = Modifier.graphicsLayer {
        val p = if (motion.reduced) 1f else progress.value
        alpha = p.coerceIn(0f, 1f)
        translationY = (p - 1f) * 8.dp.toPx()
    }
    // MochiToastHost adds 8dp after consumed status insets. Never attach a whole-capsule Undo callback.
    OverlayToast(event.takeIf { onUndo == null }, message,
        inset.padding(top = 56.dp - 8.dp).then(enter).clearAndSetSemantics {
            contentDescription = message
            liveRegion = LiveRegionMode.Polite
        })
    if (event != null && onUndo != null) {
        Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.TopCenter) {
            Row(inset.padding(top = 56.dp).padding(horizontal = t.spacing.page).then(enter)
                .background(t.colors.contentPrimary, t.shapes.pill).padding(start = t.spacing.card)
                .semantics { liveRegion = LiveRegionMode.Polite }, verticalAlignment = Alignment.CenterVertically) {
                BasicText(message, Modifier.weight(1f, fill = false),
                    style = t.typography.footnote.copy(color = t.colors.surface))
                OpenLessSemanticButton(label = "Undo", onClick = onUndo)
            }
        }
    }
}
