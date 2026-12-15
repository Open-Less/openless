package com.openless.app.mainui.compose.designsystem

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import com.openless.app.mainui.compose.designsystem.mochi.VoiceActivityIndicator
import com.openless.app.mainui.compose.designsystem.mochi.VoiceControlEnvironment
import com.openless.app.mainui.compose.designsystem.mochi.VoiceControlGlyph

/** An IME window has no Activity theme, shared backdrop or system-bar ownership. */
@Composable
internal fun OpenLessVoiceControls(
    dark: Boolean,
    label: String,
    cancelLabel: String,
    levelLabel: String,
    processingLabel: String?,
    level: Float?,
    enabled: Boolean,
    finishing: Boolean,
    cancellable: Boolean,
    microphone: Modifier,
    onToggle: () -> Unit,
    onCancel: () -> Unit,
) {
    VoiceControlEnvironment { reduced, iconsReady ->
        val tokens = remember(dark, reduced) {
            val base = OpenLessMochiAdapter.tokens(OpenLessAppearance(
                dark = dark,
                accessibility = OpenLessAccessibilityPreferences(reduceMotion = reduced, flatDark = dark),
            ))
            // Dictus microphone accent; keep the surface solid, including in dark mode.
            base.copy(colors = base.colors.copy(accent = Color(0xFF3D7EFF), onAccent = Color.White))
        }
        OpenLessTheme(tokens) {
            BoxWithConstraints(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                val target = tokens.spacing.touchTarget
                val primary = minOf(72.dp, maxHeight, (maxWidth - target * 2f).coerceAtLeast(target))
                Row(verticalAlignment = Alignment.CenterVertically) {
                    // Fixed side slots keep a pressed microphone stationary across level/phase updates.
                    Box(Modifier.size(target), contentAlignment = Alignment.Center) {
                        when {
                            processingLabel != null -> VoiceActivityIndicator(
                                Modifier.semantics { contentDescription = processingLabel },
                                tokens.spacing.progress, tokens.colors.contentPrimary,
                            )
                            level != null -> OpenLessProgress(levelLabel, level)
                        }
                    }
                    OpenLessIconButton(
                        label = label,
                        onClick = onToggle,
                        modifier = microphone.size(primary),
                        state = OpenLessComponentState(enabled = enabled),
                    ) { tint ->
                        if (iconsReady) VoiceControlGlyph(if (finishing) "square" else "mic", tint, tokens.spacing.icon)
                        else BasicText(if (finishing) "■" else "●", style = tokens.typography.body.copy(color = tint))
                    }
                    OpenLessIconButton(
                        label = cancelLabel,
                        onClick = onCancel,
                        state = OpenLessComponentState(enabled = cancellable),
                    ) { tint ->
                        if (iconsReady) VoiceControlGlyph("x", tint, tokens.spacing.icon)
                        else BasicText("×", style = tokens.typography.title.copy(color = tint))
                    }
                }
            }
        }
    }
}
