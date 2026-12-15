package com.openless.app.mainui.compose.designsystem.mochi

import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.Dp
import ui.feice.mochi.anim.mochiReduceMotion
import ui.feice.mochi.basic.MochiActivityIndicator
import ui.feice.mochi.haptic.MochiHapticScope
import ui.feice.mochi.haptic.MochiHapticSpec
import ui.feice.mochi.icons.MochiLucide
import ui.feice.mochi.icons.MochiLucideIcon
import ui.feice.mochi.sound.MochiSoundScope
import ui.feice.mochi.sound.MochiSoundSpec

/** The keyboard already supplies its own feedback. Follow system motion changes live. */
@Composable
fun VoiceControlEnvironment(content: @Composable (reduced: Boolean, iconsReady: Boolean) -> Unit) {
    val context = LocalContext.current.applicationContext
    val ready by produceState(initialValue = false, key1 = context) {
        MochiLucide.preload(context)
        value = true
    }
    val reduced = mochiReduceMotion()
    MochiHapticScope(MochiHapticSpec.Off) {
        MochiSoundScope(MochiSoundSpec.Off) { content(reduced, ready) }
    }
}

@Composable
fun VoiceControlGlyph(name: String, tint: Color, size: Dp) {
    MochiLucideIcon(name = name, tint = tint, size = size, contentDescription = null)
}

@Composable
fun VoiceActivityIndicator(modifier: Modifier, size: Dp, color: Color) {
    MochiActivityIndicator(modifier = modifier, size = size, color = color)
}
