package com.openless.app.mainui.compose.designsystem

import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.ui.AbsoluteAlignment
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.semantics.SemanticsPropertyReceiver
import androidx.compose.ui.semantics.collapse
import androidx.compose.ui.semantics.expand
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import com.openless.app.mainui.compose.designsystem.mochi.ActionPalette
import com.openless.app.mainui.compose.designsystem.mochi.MochiIconAction
import com.openless.app.mainui.compose.designsystem.mochi.OverlayGlyph
import com.openless.app.mainui.compose.designsystem.mochi.OverlayMaterial

// Native swipes use physical screen coordinates even in RTL.
internal val overlayLegendAnchors = listOf(
    Alignment.TopCenter,
    AbsoluteAlignment.CenterLeft,
    AbsoluteAlignment.CenterRight,
    Alignment.BottomCenter,
)

internal fun SemanticsPropertyReceiver.overlayGuideActions(
    onExpand: (() -> Boolean)?, onCollapse: (() -> Boolean)?,
) {
    if (onCollapse != null) collapse(action = onCollapse)
    else if (onExpand != null) expand(action = onExpand)
}

/** One full-window action, not five competing hit targets. The compass is a legend. */
@Composable
internal fun OpenLessOverlayControl(
    label: String, status: String, symbol: String, alert: Boolean, enabled: Boolean,
    expanded: Boolean, legend: List<String>, onExpand: (() -> Boolean)?, onCollapse: (() -> Boolean)?,
    onClick: () -> Unit,
) {
    val tokens = OpenLessTheme.tokens
    val colors = tokens.colors
    val target = if (expanded) 1f else 0f
    val animated by animateFloatAsState(target, tween(tokens.motion.panelMillis,
        easing = CubicBezierEasing(.32f, .72f, 0f, 1f)), label = "overlay-panel")
    val progress = if (tokens.motion.reduced) target else animated
    val ink = when {
        !enabled -> colors.disabledContent
        alert && !expanded -> colors.error
        else -> colors.contentPrimary
    }
    BoxWithConstraints(Modifier.fillMaxSize()) {
        val side = minOf(maxWidth, maxHeight)
        val circle = side / 2f
        val radius = circle + (minOf(tokens.shapes.menuRadius, side / 3f) - circle) * progress
        val shape = RoundedCornerShape(radius)
        OverlayMaterial(Modifier.fillMaxSize().border(1.dp, colors.outline, shape),
            if (enabled) colors.surface else colors.disabledContainer, radius) {
            // ButtonCore's semantic click reads rememberUpdatedState. Give each
            // binding its own slot so a retained action cannot call its successor.
            key(onClick) {
                val state = OpenLessComponentState(enabled = enabled, stateDescription = status)
                MochiIconAction(
                    modifier = Modifier.fillMaxSize().semantics {
                        overlayGuideActions(onExpand, onCollapse)
                    }.actionTarget(state, label, shape, onClick),
                    palette = ActionPalette(Color.Transparent, ink, Color.Transparent, colors.disabledContent,
                        colors.contentPrimary.copy(alpha = .16f), colors.isFlat || tokens.motion.reduced),
                    enabled = enabled, target = side, onClick = onClick,
                ) {
                    androidx.compose.foundation.layout.Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                        OverlayGlyph(symbol, ink, side * .46f, Modifier.graphicsLayer { alpha = 1f - progress })
                        if (progress > 0f) {
                            OverlayGlyph("x", ink, side * .28f, Modifier.graphicsLayer { alpha = progress })
                            legend.forEachIndexed { index, icon ->
                                OverlayGlyph(icon, ink, side * .24f, Modifier.align(overlayLegendAnchors[index])
                                    .padding(side * .055f).graphicsLayer { alpha = progress })
                            }
                        }
                    }
                }
            }
        }
    }
}
