package com.openless.app.mainui.compose.assembly

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.tween
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.graphicsLayer
import com.openless.app.mainui.compose.designsystem.OpenLessSemanticButton
import com.openless.app.mainui.compose.designsystem.OpenLessTheme

internal enum class SettingsEntry(val title: String) { Voice("Voice"), Keyboard("Keyboard"), Developer("Developer") }

@Composable
internal fun SettingsLinks(open: (SettingsEntry) -> Unit, history: () -> Unit) {
    Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
        horizontalArrangement = Arrangement.spacedBy(OpenLessTheme.tokens.spacing.card)) {
        SettingsEntry.entries.forEach { entry ->
            OpenLessSemanticButton(entry.title, onClick = { open(entry) })
        }
        OpenLessSemanticButton("History", onClick = history)
    }
}

/** One fixed slot; changing the highlighted shortcut never remounts the overview list. */
@Composable
internal fun OverviewShortcuts(open: (SettingsEntry) -> Unit) {
    val motion = OpenLessTheme.tokens.motion
    var selected by rememberSaveable { mutableStateOf(SettingsEntry.Voice) }
    val progress = remember { Animatable(1f) }
    LaunchedEffect(selected, motion.reduced) {
        if (motion.reduced) progress.snapTo(1f) else {
            progress.snapTo(0f)
            progress.animateTo(1f, tween(motion.controlMillis))
        }
    }
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(OpenLessTheme.tokens.spacing.card)) {
        OpenLessSemanticButton(
            label = "${selected.title} settings",
            modifier = Modifier.weight(1f).graphicsLayer { alpha = 0.55f + progress.value * 0.45f },
            onClick = { open(selected) },
        )
        OpenLessSemanticButton("Next · ${selected.ordinal + 1}/${SettingsEntry.entries.size}", onClick = {
            selected = SettingsEntry.entries[(selected.ordinal + 1) % SettingsEntry.entries.size]
        })
    }
}
