package com.openless.app.mainui.compose.designsystem.mochi

import androidx.compose.foundation.layout.BoxScope
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.Dp
import ui.feice.mochi.effect.glass.MochiGlassSurface
import ui.feice.mochi.icons.MochiLucide
import ui.feice.mochi.icons.MochiLucideIcon
import ui.feice.mochi.theme.MochiGlass

/** An overlay cannot sample the Activity or the underlying application. */
@Composable
fun OverlayMaterial(modifier: Modifier, fill: Color, radius: Dp, content: @Composable BoxScope.() -> Unit) {
    MochiGlassSurface(
        modifier = modifier,
        material = MochiGlass(adaptive = false, fallback = fill),
        backdrop = null,
        cornerRadius = radius,
        content = content,
    )
}

@Composable
fun OverlayGlyph(name: String, tint: Color, size: Dp, modifier: Modifier) {
    val context = LocalContext.current
    val loaded by produceState(false, context) {
        MochiLucide.preload(context)
        value = true
    }
    if (loaded) MochiLucideIcon(name = name, tint = tint, size = size, modifier = modifier)
}
