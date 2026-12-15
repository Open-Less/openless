package com.openless.app.mainui.compose.designsystem.mochi

import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import ui.feice.mochi.icons.MochiLucide
import ui.feice.mochi.icons.MochiLucideIcon
import ui.feice.mochi.theme.MochiMaterials
import ui.feice.mochi.theme.MochiTheme
import ui.feice.mochi.theme.darkColorScheme
import ui.feice.mochi.theme.lightColorScheme

/** Non-inline boundary: the app sees Compose values, never the fork's types. */
@Composable
fun MochiRoot(
    dark: Boolean,
    accent: Color,
    onAccent: Color,
    surface: Color,
    onSurface: Color,
    content: @Composable () -> Unit,
) {
    val colors = remember(dark, accent, onAccent, surface, onSurface) {
        val base = if (dark) darkColorScheme(keyColor = accent) else lightColorScheme(keyColor = accent)
        base.copy(primary = accent, onPrimary = onAccent, surface = surface, onSurface = onSurface)
    }
    MochiTheme(
        colors = colors,
        systemBarAppearance = false, // System bars and insets still belong to the existing host.
        materials = remember { MochiMaterials(scrollEdge = null) },
        content = content,
    )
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
    if (ready) {
        MochiLucideIcon(
            name = if (expanded) "x" else "plus",
            tint = if (enabled) MochiTheme.colorScheme.onPrimary else disabledTint,
            contentDescription = null,
        )
    }
}
