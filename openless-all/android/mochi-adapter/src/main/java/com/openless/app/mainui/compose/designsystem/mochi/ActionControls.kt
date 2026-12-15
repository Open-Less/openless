package com.openless.app.mainui.compose.designsystem.mochi

import androidx.compose.foundation.layout.RowScope
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.key
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.Dp
import ui.feice.mochi.basic.MochiButton
import ui.feice.mochi.basic.MochiButtonColors
import ui.feice.mochi.basic.MochiButtonDefaults
import ui.feice.mochi.basic.MochiButtonStyle
import ui.feice.mochi.basic.MochiIconButton
import ui.feice.mochi.basic.MochiProgressRing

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

// The fork owns pointer cancellation and the sole accessibility click action.
@Composable
fun MochiTextAction(
    modifier: Modifier,
    palette: ActionPalette,
    enabled: Boolean,
    target: Dp,
    radius: Dp,
    onClick: () -> Unit,
    content: @Composable RowScope.() -> Unit,
) {
    MochiButton(
        modifier = modifier,
        enabled = enabled,
        onClick = onClick,
        style = MochiButtonStyle.Filled,
        colors = palette.colors(),
        cornerRadius = radius,
        minHeight = target,
        behavior = MochiButtonDefaults.behavior(yieldToScroll = true),
        content = content,
    )
}

@Composable
fun MochiIconAction(
    modifier: Modifier,
    palette: ActionPalette,
    enabled: Boolean,
    target: Dp,
    onClick: () -> Unit,
    content: @Composable () -> Unit,
) {
    MochiIconButton(
        modifier = modifier,
        enabled = enabled,
        onClick = onClick,
        size = target,
        colors = palette.colors(),
        behavior = MochiButtonDefaults.behavior(yieldToScroll = true),
        content = content,
    )
}

@Composable
fun MochiProgress(value: Float?, modifier: Modifier, size: Dp, color: Color, reduced: Boolean) {
    // The fork stops indeterminate spin via LocalMochiReduceMotion, but still
    // interpolates determinate updates. Start at the new value in snap mode.
    key(if (reduced) value else null) {
        MochiProgressRing(progress = value, modifier = modifier, size = size, color = color)
    }
}
