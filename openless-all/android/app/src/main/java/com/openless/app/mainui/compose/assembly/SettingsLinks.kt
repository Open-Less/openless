package com.openless.app.mainui.compose.assembly

import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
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
