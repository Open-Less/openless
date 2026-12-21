@file:OptIn(androidx.compose.foundation.layout.ExperimentalLayoutApi::class)

package com.openless.app.mainui.compose.designsystem

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithCache
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.compositeOver
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.openless.app.mainui.compose.designsystem.mochi.PosterGlyph

private const val WaveStepMillis = 40
private val microphoneBlue = Color(0xFF3D7EFF)
// Darken the wireframe blue only on the return key for at least 4.5:1 contrast with its 9sp white label.
private val returnBlue = Color(0xFF006EE6)
private val minutesTeal = Color(0xFF30B0C7)
// Keep the wireframe tint, but darken its light-mode ink for at least 4.5:1 contrast at 10.5sp.
private val minutesLightInk = Color(0xFF007080)
private val minutesTealDark = Color(0xFF40CBE0)
private val syncGreen = Color(0xFF34C759)
// The light success ink falls below 4.5:1 on the wireframe's green tint at 10.5sp.
private val syncLightInk = Color(0xFF106636)
private val skies = listOf(
    listOf(Color(0xFF7AB8FF), Color(0xFFACD4FF), Color(0xFFE3F0FF)),
    listOf(Color(0xFF86A8FF), Color(0xFFB8CAFF), Color(0xFFEAEFFF)),
    listOf(Color(0xFF6CC7E8), Color(0xFFA9E1F5), Color(0xFFE6F7FC)),
)

/** The gallery contains illustrations, never the user's keyboard, transcript or sync state. */
@Composable
internal fun PosterIllustration(index: Int, wave: Int?) {
    val tokens = OpenLessTheme.tokens
    val sky = when {
        tokens.appearance.accessibility.forcedColors -> Modifier.background(tokens.colors.surfaceMuted)
        tokens.colors.isDark -> Modifier.background(Color(0xFF141416))
        else -> Modifier.drawWithCache {
            val background = Brush.verticalGradient(skies[index])
            fun cloud(x: Float) = Brush.radialGradient(
                listOf(Color.White.copy(alpha = 0.68f), Color.Transparent),
                center = Offset(size.width * x, size.height * 0.85f), radius = size.width * 0.52f,
            )
            val glow = cloud(if (index == 2) 0.78f else 0.22f)
            val right = if (index == 0) cloud(0.82f) else null
            onDrawBehind {
                drawRect(background)
                drawRect(glow)
                if (right != null) drawRect(right)
            }
        }
    }
    Box(Modifier.fillMaxSize().then(sky).padding(horizontal = 22.dp), contentAlignment = Alignment.TopCenter) {
        if (index == 0) {
            CompositionLocalProvider(LocalLayoutDirection provides LayoutDirection.Ltr) { KeyboardArt(wave) }
        } else {
            DeviceArt(style = index == 1, wave = wave)
        }
    }
}

// Animate just the glyph layers. Leaving the selected page or enabling reduced
// motion disposes the effect and restores the untransformed artwork immediately.
@Composable
private fun Modifier.wave(pulse: Int?, step: Int): Modifier {
    if (pulse == null) return this
    val duration = OpenLessTheme.tokens.motion.controlMillis
    val progress = remember(pulse) { Animatable(0f) }
    LaunchedEffect(progress) {
        progress.animateTo(1f, tween(durationMillis = duration, delayMillis = 30 + step * WaveStepMillis))
    }
    return graphicsLayer {
        val t = progress.value
        scaleX = 1f + 0.72f * t * (1f - t)
        scaleY = scaleX
    }
}

@Composable
private fun KeyboardArt(wave: Int?) {
    val tokens = OpenLessTheme.tokens
    val colors = tokens.colors
    val shell = RoundedCornerShape(15.dp)
    val base = if (colors.isDark || tokens.appearance.accessibility.forcedColors) colors.surface else Color(0xFFDFE2E8)
    Column(
        Modifier.width(246.dp).background(base, shell).border(0.5.dp, colors.divider, shell)
            .padding(start = 4.dp, end = 4.dp, top = 5.dp, bottom = 6.dp),
        verticalArrangement = Arrangement.spacedBy(3.5.dp),
    ) {
        FlowRow(Modifier.fillMaxWidth().padding(horizontal = 3.dp),
            horizontalArrangement = Arrangement.spacedBy(5.dp, Alignment.End), verticalArrangement = Arrangement.spacedBy(3.dp)) {
            Row(Modifier.testTag("poster.keyboard.style").heightIn(min = 20.dp)
                .background(tokens.glass.container, tokens.shapes.pill)
                .border(0.5.dp, tokens.glass.border, tokens.shapes.pill).padding(horizontal = 7.dp),
                verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                Box(Modifier.wave(wave, 0)) { PosterGlyph("sparkles", 9.dp, colors.contentPrimary) }
                BasicText("口语精简", style = tokens.typography.captionSmall.copy(fontSize = 9.sp, lineHeight = 12.sp))
                Box(Modifier.wave(wave, 1)) { PosterGlyph("chevron-down", 8.dp, colors.contentPrimary) }
            }
            Box(Modifier.size(38.dp, 25.dp).background(colors.surfaceElevated, CircleShape)
                .border(1.5.dp, microphoneBlue.copy(alpha = 0.45f), CircleShape), contentAlignment = Alignment.Center) {
                Box(Modifier.size(31.dp, 19.dp).background(microphoneBlue, CircleShape).wave(wave, 2),
                    contentAlignment = Alignment.Center) { PosterGlyph("mic", 10.dp, Color.White) }
            }
        }
        KeyStrip { "qwertyuiop".forEach { KeyCap(it.toString()) } }
        KeyStrip(Modifier.padding(horizontal = 9.dp)) { "asdfghjkl".forEach { KeyCap(it.toString()) } }
        KeyStrip {
            KeyCap("", 1.48f, "arrow-big-up", wave, 3)
            "zxcvbnm".forEach { KeyCap(it.toString()) }
            KeyCap("", 1.48f, "delete", wave, 4)
        }
        KeyStrip {
            KeyCap("123", 1.18f)
            KeyCap("", 1.05f, "globe", wave, 5)
            KeyCap("中", 1.10f)
            KeyCap("空格", 4.45f)
            KeyCap("换行", 2.2f, returnKey = true)
        }
    }
}

@Composable
private fun KeyStrip(modifier: Modifier = Modifier, content: @Composable RowScope.() -> Unit) {
    Row(modifier.fillMaxWidth().height(IntrinsicSize.Max), horizontalArrangement = Arrangement.spacedBy(2.5.dp), content = content)
}

@Composable
private fun RowScope.KeyCap(
    text: String, span: Float = 1f, glyph: String? = null, wave: Int? = null, step: Int = 0,
    returnKey: Boolean = false,
) {
    val tokens = OpenLessTheme.tokens
    val colors = tokens.colors
    val forced = tokens.appearance.accessibility.forcedColors
    val fill = when {
        returnKey -> if (forced) colors.accent else returnBlue
        colors.isDark -> colors.surfaceMuted
        else -> colors.surfaceElevated
    }
    Box(Modifier.weight(span).heightIn(min = 20.dp).fillMaxHeight()
        .background(fill, RoundedCornerShape(5.5.dp)),
        contentAlignment = Alignment.Center) {
        if (glyph == null) {
            val size = if (span == 1f) 10.5.sp else 9.sp
            val ink = when {
                !returnKey -> colors.contentPrimary
                forced -> colors.onAccent
                else -> Color.White
            }
            BasicText(text, style = tokens.typography.caption.copy(fontSize = size, lineHeight = size, color = ink))
        } else {
            Box(Modifier.wave(wave, step)) { PosterGlyph(glyph, 10.dp, colors.contentPrimary) }
        }
    }
}

@Composable
private fun DeviceArt(style: Boolean, wave: Int?) {
    val tokens = OpenLessTheme.tokens
    val colors = tokens.colors
    val shape = RoundedCornerShape(bottomStart = 28.dp, bottomEnd = 28.dp)
    val body = tokens.typography.captionSmall.copy(fontSize = 10.5.sp, lineHeight = 15.sp, color = colors.contentSecondary)
    Column(Modifier.width(244.dp).background(colors.surface, shape).border(1.dp, colors.outline, shape)
        .padding(start = 12.dp, end = 12.dp, top = 14.dp, bottom = 12.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp)) {
        FlowRow(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween,
            verticalArrangement = Arrangement.spacedBy(5.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(5.dp)) {
                PosterMark(Modifier.size(16.dp).wave(wave, 0))
                BasicText(if (style) "润色 · 翻译" else "个人词典", style = tokens.typography.captionSmall.copy(fontWeight = FontWeight.Bold))
            }
            if (style) Chip("口语精简", Modifier.wave(wave, 1))
            else Chip("E2EE 同步", Modifier.wave(wave, 1), ChipRole.Sync)
        }
        Column(Modifier.fillMaxWidth().background(colors.surfaceElevated, RoundedCornerShape(16.dp)).padding(12.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp)) {
            if (style) {
                BasicText("呃明天三点同步一下那个设计稿", style = body.copy(textDecoration = TextDecoration.LineThrough))
                BasicText("明天下午三点同步移动端设计稿。", style = tokens.typography.caption.copy(
                    fontSize = 11.5.sp, lineHeight = 16.7.sp, fontWeight = FontWeight.SemiBold))
            }
            FlowRow(horizontalArrangement = Arrangement.spacedBy(5.dp), verticalArrangement = Arrangement.spacedBy(5.dp)) {
                if (style) {
                    Chip("EN 实时翻译", Modifier.wave(wave, 2))
                    Chip("邮件纪要", Modifier.wave(wave, 3), ChipRole.Minutes)
                } else {
                    listOf("OpenLess", "SenseVoice", "SwiftUI", "液态玻璃").forEachIndexed { i, label ->
                        Chip(label, Modifier.wave(wave, i + 2))
                    }
                }
            }
            if (!style) BasicText("跨端加密同步 · 识别更精准", style = body)
        }
    }
}

private enum class ChipRole { Standard, Minutes, Sync }

@Composable
private fun Chip(label: String, modifier: Modifier, role: ChipRole = ChipRole.Standard) {
    val tokens = OpenLessTheme.tokens
    val colors = tokens.colors
    val forced = tokens.appearance.accessibility.forcedColors
    val fill = when (role) {
        ChipRole.Standard -> colors.accentContainer
        ChipRole.Sync -> if (forced) colors.accent else syncGreen.copy(alpha = 0.14f).compositeOver(colors.surface)
        // The pad underneath is solid, so bake in the wireframe tint even without sampling.
        ChipRole.Minutes -> if (forced) colors.accent else minutesTeal.copy(alpha = 0.14f).compositeOver(colors.surfaceElevated)
    }
    val ink = when (role) {
        ChipRole.Standard -> colors.onAccentContainer
        ChipRole.Sync -> when {
            forced -> colors.onAccent
            colors.isDark -> colors.success
            else -> syncLightInk
        }
        ChipRole.Minutes -> when {
            forced -> colors.onAccent
            colors.isDark -> minutesTealDark
            else -> minutesLightInk
        }
    }
    BasicText(label, modifier.background(fill, CircleShape).padding(horizontal = 9.dp, vertical = 3.dp),
        style = tokens.typography.captionSmall.copy(fontSize = 10.5.sp, lineHeight = 14.sp, color = ink, fontWeight = FontWeight.SemiBold))
}
