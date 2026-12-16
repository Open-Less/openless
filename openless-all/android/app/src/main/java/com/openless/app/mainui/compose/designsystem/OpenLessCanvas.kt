package com.openless.app.mainui.compose.designsystem

import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.remember
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithCache
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.scale
import com.openless.app.mainui.compose.designsystem.mochi.MochiBackdropLayers
import com.openless.app.mainui.compose.designsystem.mochi.supportsBackdropSampling

internal val LocalCanvasBody = staticCompositionLocalOf { false }
private val CanvasEaseOut = CubicBezierEasing(0f, 0f, 0.58f, 1f)

/**
 * Install once per window. Only [content] is recorded. [floating] is drawn
 * afterwards, so a bar/menu can sample the page but can never record itself.
 * The caller supplies real renderer capability and insets its own slots.
 */
@Composable
fun OpenLessCanvas(
    appearance: OpenLessAppearance,
    hardwareAccelerated: Boolean,
    modifier: Modifier = Modifier,
    receded: Boolean = false,
    floating: @Composable () -> Unit = {},
    content: @Composable () -> Unit,
) {
    val available = hardwareAccelerated && supportsBackdropSampling()
    val tokens = remember(appearance, available) {
        OpenLessMochiAdapter.tokens(appearance, backdropAvailable = available)
    }
    val body = remember(appearance) { OpenLessMochiAdapter.tokens(appearance) }
    val portal = remember { OpenLessPortalHost() }
    OpenLessTheme(tokens) {
        MochiBackdropLayers(
            canvas = tokens.colors.canvas,
            sampled = tokens.glass.enabled,
            modifier = modifier,
            source = {
                CanvasBackground(tokens, receded || portal.recessed)
                CompositionLocalProvider(
                    LocalCanvasBody provides true,
                    LocalOpenLessTokens provides body,
                    LocalOpenLessPortal provides portal,
                    content = content,
                )
            },
            floating = { portal.Render(floating = floating) },
        )
    }
}

/** Existing route roots paint `canvas`. Let that paint show the persistent
 * canvas through, without changing solid cards or the RGB of local scrims.
 * Do not install around content that also uses canvas as foreground ink. */
@Composable
internal fun OpenLessPageLayer(transparent: Boolean, content: @Composable () -> Unit) {
    val tokens = OpenLessTheme.tokens
    val page = remember(tokens, transparent) {
        if (transparent) tokens.copy(colors = tokens.colors.copy(canvas = tokens.colors.canvas.copy(alpha = 0f)))
        else tokens
    }
    CompositionLocalProvider(LocalOpenLessTokens provides page, content = content)
}

@Composable
private fun CanvasBackground(tokens: OpenLessTokens, receded: Boolean) {
    val motion = tokens.motion
    val skyTarget = if (tokens.colors.isFlat || receded) 0f else 1f
    val blackTarget = if (receded) 1f else 0f
    val sky = animateFloatAsState(
        skyTarget,
        tween(if (tokens.colors.isDark || receded) motion.skyExitMillis else motion.skyMillis, easing = CanvasEaseOut),
        label = "BG-02",
    )
    val black = animateFloatAsState(
        blackTarget,
        tween(motion.backdropMillis, easing = CanvasEaseOut),
        label = "BG-01",
    )
    Box(Modifier.fillMaxSize().background(tokens.colors.canvas).drawWithCache {
        val center = Offset(size.width * 0.5f, -size.height * 0.03f)
        val radius = (size.width * 1.32f).coerceAtLeast(1f)
        val wash = Brush.radialGradient(
            0f to Color(0xFF7AB8FF).copy(alpha = 0.30f),
            0.42f to Color(0xFFB6DAFF).copy(alpha = 0.13f),
            0.74f to Color(0xFFEFF4FA).copy(alpha = 0f),
            center = center,
            radius = radius,
        )
        onDrawBehind {
            val glow = if (motion.reduced) skyTarget else sky.value
            if (glow > 0f && size.height > 0f) {
                scale(1f, size.height * 0.44f / radius, pivot = center) {
                    drawCircle(wash, radius, center, alpha = glow)
                }
            }
            val mask = if (motion.reduced) blackTarget else black.value
            if (mask > 0f) drawRect(Color.Black, alpha = mask)
        }
    })
}
