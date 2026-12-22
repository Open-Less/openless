package com.openless.app.mainui.compose.designsystem.mochi

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.platform.LocalContext
import ui.feice.mochi.anim.LocalMochiReduceMotion
import ui.feice.mochi.anim.mochiReduceMotion
import ui.feice.mochi.effect.glass.LocalMochiGlassShadow
import ui.feice.mochi.effect.glass.MochiNoGlassShadow
import ui.feice.mochi.icons.MochiLucide
import ui.feice.mochi.icons.MochiLucideDefaults
import ui.feice.mochi.icons.MochiLucideIcon
import ui.feice.mochi.theme.MochiGlass
import ui.feice.mochi.theme.MochiGlassStyle
import ui.feice.mochi.theme.MochiMaterials
import ui.feice.mochi.theme.MochiTheme
import ui.feice.mochi.theme.darkColorScheme
import ui.feice.mochi.theme.lightColorScheme
import ui.feice.mochi.theme.mochiGlassMaterials

@Composable
fun currentMochiReduceMotion(): Boolean = mochiReduceMotion()

/** Non-inline boundary: the app sees Compose values, never the fork's types. */
@Composable
fun MochiRoot(
    dark: Boolean,
    accent: Color,
    onAccent: Color,
    surface: Color,
    onSurface: Color,
    sampled: Boolean,
    flat: Boolean,
    reducedMotion: Boolean,
    content: @Composable () -> Unit,
) {
    val colors = remember(dark, accent, onAccent, surface, onSurface) {
        val base = if (dark) darkColorScheme(keyColor = accent) else lightColorScheme(keyColor = accent)
        base.copy(primary = accent, onPrimary = onAccent, surface = surface, onSurface = onSurface)
    }
    val materials = remember(sampled, flat, surface) {
        if (!sampled) {
            MochiMaterials(scrollEdge = null)
        } else {
            val bar = MochiGlass(
                style = if (flat) MochiGlassStyle.Frosted else MochiGlassStyle.Regular,
                adaptive = false,
                fallback = surface,
            )
            mochiGlassMaterials(
                glass = bar,
                menu = if (flat) bar else bar.copy(style = MochiGlassStyle.Thick),
                scrollEdge = null,
            )
        }
    }
    MochiTheme(
        colors = colors,
        systemBarAppearance = false, // System bars and insets still belong to the existing host.
        materials = materials,
    ) {
        CompositionLocalProvider(
            LocalMochiReduceMotion provides if (reducedMotion) true else null,
            LocalMochiGlassShadow provides if (flat) MochiNoGlassShadow else LocalMochiGlassShadow.current,
            content = content,
        )
    }
}

/** The parent button owns the localized action name, focus, click and selected state. */
@Composable
fun MochiFabGlyph(expanded: Boolean, enabled: Boolean, disabledTint: Color) {
    val context = LocalContext.current
    // The first vector lookup otherwise reads and indexes the asset on the UI thread.
    val ready by produceState(initialValue = false, key1 = context) {
        MochiLucide.preload(context)
        value = true
    }
    val tint = if (enabled) MochiTheme.colorScheme.onPrimary else disabledTint
    val iconSize = MochiLucideDefaults.Size
    if (ready) {
        MochiLucideIcon(
            name = if (expanded) "x" else "plus",
            tint = tint,
            size = iconSize,
            contentDescription = null,
        )
    } else {
        // Two perpendicular strokes keep the action identifiable without reading assets.
        Canvas(Modifier.size(iconSize)) {
            val unit = size.minDimension / 24f
            val arm = if (expanded) Offset(6f * unit, 6f * unit) else Offset(7f * unit, 0f)
            val cross = Offset(-arm.y, arm.x)
            val stroke = 1.5f * unit
            drawLine(tint, center - arm, center + arm, stroke, StrokeCap.Round)
            drawLine(tint, center - cross, center + cross, stroke, StrokeCap.Round)
        }
    }
}
