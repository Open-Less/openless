package com.openless.app.mainui.compose.designsystem.mochi

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.Dp
import ui.feice.mochi.effect.glass.LocalMochiBackdrop
import ui.feice.mochi.effect.glass.MochiGlassSurface
import ui.feice.mochi.effect.glass.mochiBackdropSource
import ui.feice.mochi.effect.glass.rememberMochiBackdrop
import ui.feice.mochi.theme.MochiGraphics
import ui.feice.mochi.theme.MochiGraphicsLevel
import ui.feice.mochi.theme.MochiTheme

/** The fork can blur on Android 12 even without the Android 13 shader path. */
@Composable
fun supportsBackdropSampling(): Boolean = MochiGraphics.blur && MochiGraphics.level >= MochiGraphicsLevel.High

/** Only the first sibling is recorded. Never expose the recording to its own descendants. */
@Composable
fun MochiBackdropLayers(
    canvas: Color,
    sampled: Boolean,
    modifier: Modifier,
    source: @Composable () -> Unit,
    floating: @Composable () -> Unit,
) {
    val backdrop = if (sampled) rememberMochiBackdrop(background = canvas) else null
    Box(modifier.fillMaxSize()) {
        Box(Modifier.fillMaxSize().mochiBackdropSource(backdrop)) {
            CompositionLocalProvider(LocalMochiBackdrop provides null, content = source)
        }
        CompositionLocalProvider(LocalMochiBackdrop provides backdrop, content = floating)
    }
}

@Composable
fun hasBackdropSource(): Boolean = LocalMochiBackdrop.current != null

/** Paint behind, rather than reparenting the slot when the renderer changes. */
@Composable
fun MochiFloatingMaterial(modifier: Modifier, menu: Boolean, radius: Dp?) {
    val materials = MochiTheme.materials
    MochiGlassSurface(
        modifier = modifier,
        material = if (menu) materials.menuGlass else materials.bar,
        backdrop = LocalMochiBackdrop.current,
        cornerRadius = radius,
    ) {}
}
