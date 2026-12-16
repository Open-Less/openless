package com.openless.app.mainui.compose.designsystem.mochi

import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.Dp
import ui.feice.mochi.basic.MochiActivityIndicator

/** MochiRoot supplies motion preferences. The fork owns the static pose and progress semantics. */
@Composable
fun ActivityIndicator(modifier: Modifier, size: Dp, color: Color) {
    MochiActivityIndicator(modifier = modifier, size = size, color = color)
}
