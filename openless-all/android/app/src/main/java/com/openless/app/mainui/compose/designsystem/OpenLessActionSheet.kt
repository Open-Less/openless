package com.openless.app.mainui.compose.designsystem

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusProperties
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.semantics.*
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.openless.app.mainui.compose.designsystem.mochi.ActionPalette
import com.openless.app.mainui.compose.designsystem.mochi.MochiTextAction
import kotlinx.coroutines.launch

internal data class DestructivePrompt(val title: String, val confirm: String, val cancel: String, val busy: Boolean)

/** ACT-01. The fork's ConfirmationDialog is centered and its popover removes Cancel.
 * Use the product bottom layout around two real, independently guarded button controls. */
@Composable
internal fun OpenLessActionSheet(prompt: DestructivePrompt?, onConfirm: () -> Unit, onCancel: () -> Unit) {
    val t = OpenLessTheme.tokens
    val open = prompt != null
    var outgoing by remember { mutableStateOf<DestructivePrompt?>(null) }
    val panel = remember { Animatable(0f) }
    val mask = remember { Animatable(0f) }
    val reduced = t.motion.reduced
    SideEffect { if (open) outgoing = prompt }
    LaunchedEffect(open, reduced) {
        if (!open && outgoing == null) return@LaunchedEffect
        val target = if (open) 1f else 0f
        if (reduced) {
            mask.snapTo(target)
            panel.snapTo(target)
        } else {
            val dim = launch {
                // ACT-01 has its own scrim, independent of both the panel and the canvas mask.
                mask.animateTo(target, tween(210, easing = CubicBezierEasing(0f, 0f, .58f, 1f)))
            }
            panel.animateTo(target, if (open) tween(280, easing = CubicBezierEasing(.22f, 1f, .36f, 1f))
                else tween(200, easing = CubicBezierEasing(.4f, 0f, 1f, 1f)))
            dim.join()
        }
        if (!open) outgoing = null
    }
    val shown = prompt ?: outgoing?.takeUnless { reduced } ?: return
    val interactive = open && !shown.busy
    val cancel = remember { FocusRequester() }
    val confirm = remember { FocusRequester() }
    val currentCancel by rememberUpdatedState(onCancel)
    val group = RoundedCornerShape(14.dp)
    Box(Modifier.fillMaxSize()) {
        Box(Modifier.matchParentSize().graphicsLayer { alpha = if (reduced) 1f else mask.value }
            .background(Color.Black.copy(alpha = if (t.colors.isDark) .56f else .34f))
            .pointerInput(interactive) {
                detectTapGestures { if (interactive) currentCancel() }
            }.clearAndSetSemantics { invisibleToUser() })
        Column(Modifier.align(Alignment.BottomCenter).fillMaxWidth().safeDrawingPadding().imePadding()
            .graphicsLayer { translationY = if (reduced) 0f else (1f - panel.value) * (size.height + 28.dp.toPx()) }
            .then(if (open) Modifier.semantics { paneTitle = shown.title }
                else Modifier.clearAndSetSemantics { invisibleToUser() })
            .verticalScroll(rememberScrollState()).padding(horizontal = 10.dp).padding(bottom = 20.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Column(Modifier.fillMaxWidth().background(t.colors.surfaceElevated, group)) {
                BasicText(shown.title, Modifier.fillMaxWidth().padding(horizontal = t.spacing.page, vertical = 13.dp)
                    .semantics { heading() }, style = t.typography.footnote.copy(
                    color = t.colors.contentSecondary, textAlign = TextAlign.Center, fontWeight = FontWeight.SemiBold))
                Spacer(Modifier.fillMaxWidth().height(.5.dp).background(t.colors.divider))
                SheetButton(shown.confirm, true, interactive, confirm, cancel, onConfirm)
            }
            SheetButton(shown.cancel, false, interactive, cancel, confirm, onCancel)
        }
    }
    LaunchedEffect(interactive) { if (interactive) cancel.requestFocus() }
}

@Composable
private fun SheetButton(label: String, destructive: Boolean, enabled: Boolean, focus: FocusRequester,
                        other: FocusRequester, click: () -> Unit) {
    val t = OpenLessTheme.tokens
    val ink = if (destructive) t.colors.error else t.colors.accent
    val radius = 14.dp
    val guarded = { if (enabled) click() }
    val palette = ActionPalette(t.colors.surfaceElevated, ink, t.colors.disabledContainer, t.colors.disabledContent,
        t.colors.contentPrimary.copy(alpha = .14f), t.colors.isFlat || t.motion.reduced)
    MochiTextAction(
        modifier = Modifier.fillMaxWidth().focusRequester(focus).focusProperties {
            previous = other; next = other; up = other; down = other; left = other; right = other
        }.actionTarget(OpenLessComponentState(enabled = enabled), null, RoundedCornerShape(radius), guarded),
        palette = palette, enabled = enabled, target = 56.dp, radius = radius, onClick = guarded,
    ) {
        BasicText(label, style = t.typography.headline.copy(fontSize = 18.sp,
            color = if (enabled) ink else t.colors.disabledContent, textAlign = TextAlign.Center))
    }
}
