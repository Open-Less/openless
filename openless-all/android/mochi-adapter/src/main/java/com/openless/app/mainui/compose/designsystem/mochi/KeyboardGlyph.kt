package com.openless.app.mainui.compose.designsystem.mochi

import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import ui.feice.mochi.icons.MochiLucide
import ui.feice.mochi.icons.MochiLucideIcon

enum class KeyboardGlyph { SHIFT, CAPS, BACKSPACE, EXPAND, COLLAPSE, CLEAR }

/** The enclosing action owns the localized name and its enabled state. */
@Composable
fun KeyboardSymbol(glyph: KeyboardGlyph, ink: Color, loading: @Composable () -> Unit) {
    val context = LocalContext.current
    val ready by produceState(initialValue = false, key1 = context) {
        MochiLucide.preload(context)
        value = true
    }
    if (!ready) {
        loading()
        return
    }
    val name = when (glyph) {
        KeyboardGlyph.SHIFT -> "arrow-big-up"
        KeyboardGlyph.CAPS -> "arrow-big-up-dash"
        KeyboardGlyph.BACKSPACE -> "delete"
        KeyboardGlyph.EXPAND -> "chevron-down"
        KeyboardGlyph.COLLAPSE -> "chevron-up"
        KeyboardGlyph.CLEAR -> "x"
    }
    // CAPS inherits the regular Shift key's icon box, not the compact preview size.
    val size = when (glyph) {
        KeyboardGlyph.SHIFT, KeyboardGlyph.CAPS, KeyboardGlyph.BACKSPACE -> 15.dp
        KeyboardGlyph.EXPAND, KeyboardGlyph.COLLAPSE, KeyboardGlyph.CLEAR -> 18.dp
    }
    MochiLucideIcon(name = name, tint = ink, size = size, contentDescription = null)
}
