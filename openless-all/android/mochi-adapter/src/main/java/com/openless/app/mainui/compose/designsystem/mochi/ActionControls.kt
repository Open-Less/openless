package com.openless.app.mainui.compose.designsystem.mochi

import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.RowScope
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.key
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.PointerEvent
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.PointerEventType
import androidx.compose.ui.input.pointer.PointerId
import androidx.compose.ui.input.pointer.changedToDownIgnoreConsumed
import androidx.compose.ui.input.pointer.changedToUp
import androidx.compose.ui.node.ModifierNodeElement
import androidx.compose.ui.node.PointerInputModifierNode
import androidx.compose.ui.platform.LocalViewConfiguration
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import ui.feice.mochi.basic.MochiButton
import ui.feice.mochi.basic.MochiButtonColors
import ui.feice.mochi.basic.MochiButtonDefaults
import ui.feice.mochi.basic.MochiButtonStyle
import ui.feice.mochi.basic.MochiIconButton
import ui.feice.mochi.basic.MochiProgressRing
import ui.feice.mochi.basic.MochiSegmentedControl
import ui.feice.mochi.basic.MochiSegmentedDefaults
import ui.feice.mochi.basic.MochiSwitch
import ui.feice.mochi.basic.MochiTextField
import ui.feice.mochi.haptic.MochiHapticScope
import ui.feice.mochi.haptic.MochiHapticSpec
import ui.feice.mochi.list.MochiListDefaults
import ui.feice.mochi.list.MochiListLeadingStyle
import ui.feice.mochi.list.MochiListRow
import ui.feice.mochi.navigation.MochiBackButton
import ui.feice.mochi.theme.MochiTheme
import kotlinx.collections.immutable.toImmutableList

@Immutable
data class ActionPalette(
    val fill: Color,
    val ink: Color,
    val disabledFill: Color,
    val disabledInk: Color,
    val pressed: Color,
    val flat: Boolean,
)

private fun ActionPalette.colors() = MochiButtonColors(
    container = fill,
    content = ink,
    outline = Color.Transparent,
    pressedContainer = pressed,
    glow = if (flat) Color.Transparent else Color.White.copy(alpha = 0.18f),
    disabledContainer = disabledFill,
    disabledContent = disabledInk,
)

// ButtonCore calls the same callback for semantics and touch. Its Main pass
// consumes even a normal up, so only inspect release eligibility in Initial.
private class ReleaseGate(val backTouchSlop: Float? = null) {
    var allowed = true // No pointer: leave the fork's accessibility action available.
}

private data class ObserveRelease(val gate: ReleaseGate) : ModifierNodeElement<ReleaseObserver>() {
    override fun create() = ReleaseObserver(gate)
    override fun update(node: ReleaseObserver) { node.gate = gate }
}

private class ReleaseObserver(var gate: ReleaseGate) : Modifier.Node(), PointerInputModifierNode {
    private var owner: PointerId? = null
    private var origin = Offset.Zero
    private var yielded = false

    override fun interceptOutOfBoundsChildEvents() = true // Include the fork's expanded touch target.

    override fun onPointerEvent(pointerEvent: PointerEvent, pass: PointerEventPass, bounds: IntSize) {
        if (pass == PointerEventPass.Initial && owner == null) {
            val down = pointerEvent.changes.firstOrNull { it.changedToDownIgnoreConsumed() } ?: return
            owner = down.id
            origin = down.position
        }
        val change = pointerEvent.changes.firstOrNull { it.id == owner } ?: return
        if (pass == PointerEventPass.Initial) {
            // Back consumes even tiny moves in Main. Latch excursions in Initial instead:
            // neither reversing nor the page translating under the finger re-arms a tap.
            val slop = gate.backTouchSlop
            if (slop != null && (change.isConsumed || pointerEvent.changes.size != 1 ||
                    (change.position - origin).getDistance() > slop ||
                    (!change.pressed && pointerEvent.type != PointerEventType.Release))) yielded = true
            gate.allowed = !yielded && change.changedToUp()
        } else if (pass == PointerEventPass.Final) {
            if (!change.pressed) reset()
            else if (gate.backTouchSlop == null && change.previousPressed && change.isConsumed) yielded = true
        }
    }

    // HitPathTracker cancels children FIRST. During the fork's synthetic Main
    // release we are still closed: no real up tunneled through this ancestor.
    override fun onCancelPointerInput() = reset()
    override fun onDetach() = reset()

    private fun reset() {
        owner = null
        origin = Offset.Zero
        yielded = false
        gate.allowed = true
    }
}

@Composable
fun MochiTextAction(
    modifier: Modifier,
    palette: ActionPalette,
    enabled: Boolean,
    target: Dp,
    radius: Dp,
    onClick: () -> Unit,
    keyboard: Boolean = false,
    content: @Composable RowScope.() -> Unit,
) {
    val gate = remember { ReleaseGate() }
    val feedback = MochiTheme.feedback
    MochiHapticScope(MochiHapticSpec.Off) {
        MochiButton(
            modifier = modifier.then(ObserveRelease(gate)),
            enabled = enabled,
            onClick = {
                if (enabled && gate.allowed) {
                    if (!keyboard) feedback.tap()
                    onClick()
                }
            },
            style = MochiButtonStyle.Filled,
            contentPadding = if (keyboard) PaddingValues(0.dp) else MochiButtonDefaults.ContentPadding,
            colors = palette.colors(),
            cornerRadius = radius,
            minHeight = target,
            behavior = MochiButtonDefaults.behavior(yieldToScroll = true),
            content = content,
        )
    }
}

@Composable
fun MochiIconAction(
    modifier: Modifier,
    palette: ActionPalette,
    enabled: Boolean,
    target: Dp,
    onClick: () -> Unit,
    keyboardRadius: Dp? = null,
    content: @Composable () -> Unit,
) {
    val gate = remember { ReleaseGate() }
    val feedback = MochiTheme.feedback
    MochiHapticScope(MochiHapticSpec.Off) {
        MochiIconButton(
            modifier = modifier.then(ObserveRelease(gate)),
            enabled = enabled,
            onClick = {
                if (enabled && gate.allowed) {
                    if (keyboardRadius == null) feedback.tap()
                    onClick()
                }
            },
            size = target,
            cornerRadius = keyboardRadius,
            colors = palette.colors(),
            behavior = MochiButtonDefaults.behavior(yieldToScroll = true),
            content = content,
        )
    }
}

/** The fork supplies the localized label, icon and click semantics. The host owns navigation. */
@Composable
fun NavigationBackAction(modifier: Modifier, onClick: () -> Unit) {
    val slop = LocalViewConfiguration.current.touchSlop
    val gate = remember(slop) { ReleaseGate(backTouchSlop = slop) }
    val feedback = MochiTheme.feedback
    MochiHapticScope(MochiHapticSpec.Off) {
        MochiBackButton(
            modifier = modifier.then(ObserveRelease(gate)),
            onClick = {
                if (gate.allowed) {
                    feedback.tap()
                    onClick()
                }
            },
        )
    }
}

@Composable
fun MochiProgress(value: Float?, modifier: Modifier, size: Dp, color: Color, reduced: Boolean) {
    // The fork stops indeterminate spin via LocalMochiReduceMotion, but still
    // interpolates determinate updates. Start at the new value in snap mode.
    key(if (reduced) value else null) {
        MochiProgressRing(progress = value, modifier = modifier, size = size, color = color)
    }
}

/** OpenLess-owned boundary for the pinned fork's real segmented control. */
@Composable
fun OpenLessSegmentedControl(
    selectedIndex: Int,
    labels: List<String>,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    semanticsModifier: Modifier = Modifier,
    onSelect: (Int) -> Unit,
) {
    MochiSegmentedControl(
        selectedIndex = selectedIndex.coerceIn(0, (labels.size - 1).coerceAtLeast(0)),
        onSelect = onSelect,
        items = labels.toImmutableList(),
        modifier = modifier.then(semanticsModifier),
        enabled = enabled,
        colors = MochiSegmentedDefaults.colors(),
        behavior = MochiSegmentedDefaults.behavior(),
    )
}

/** OpenLess-owned boundary for the pinned fork's real list row. */
@Composable
fun OpenLessListRow(
    title: String,
    modifier: Modifier = Modifier,
    subtitle: String? = null,
    enabled: Boolean = true,
    trailing: (@Composable () -> Unit)? = null,
    semanticsModifier: Modifier = Modifier,
    onClick: (() -> Unit)? = null,
) {
    MochiListRow(
        title = title,
        modifier = modifier.then(semanticsModifier),
        onClick = onClick,
        chevron = onClick != null,
        subtitle = subtitle,
        trailing = trailing,
        enabled = enabled,
        colors = MochiListDefaults.colors(),
        leadingStyle = MochiListLeadingStyle.Symbol,
    )
}

/** OpenLess-owned boundary for the pinned fork's real switch. */
@Composable
fun OpenLessSwitch(
    checked: Boolean,
    enabled: Boolean,
    modifier: Modifier = Modifier,
    onCheckedChange: (Boolean) -> Unit,
) {
    MochiSwitch(
        checked = checked,
        onCheckedChange = onCheckedChange,
        modifier = modifier,
        enabled = enabled,
    )
}

@Composable
fun OpenLessTextField(
    value: String,
    onValueChange: (String) -> Unit,
    modifier: Modifier = Modifier,
    placeholder: String = "",
    enabled: Boolean = true,
    error: String? = null,
    supportingText: String? = null,
    maxLength: Int = 20,
    textStyle: TextStyle,
) {
    MochiTextField(
        value = value,
        onValueChange = onValueChange,
        modifier = modifier,
        placeholder = placeholder,
        enabled = enabled,
        singleLine = true,
        error = error,
        supportingText = supportingText,
        maxLength = maxLength,
        clearButton = false,
        textStyle = textStyle,
    )
}
