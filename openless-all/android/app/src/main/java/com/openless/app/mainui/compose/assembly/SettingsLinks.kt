package com.openless.app.mainui.compose.assembly

import com.openless.app.NativeKeyboardSettingsActivity.Destination
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import com.openless.app.mainui.compose.designsystem.OpenLessSemanticButton
import com.openless.app.mainui.compose.designsystem.OpenLessTheme
import com.openless.app.mainui.compose.overview.OverviewShortcutDestination

internal enum class SettingsEntry(val title: String, val keyboardDestination: Destination? = null) {
    Voice("Voice"),
    Keyboard("Keyboard", Destination.Home),
    Developer("Developer"),
    Typing("Typing", Destination.Typing),
    Installation("Installation"),
    Schemes("输入方案与词库", Destination.Schemes),
    Layout("外观与布局", Destination.Layout),
    Feedback("按键反馈与手势", Destination.Feedback),
    Hardware("外接键盘", Destination.Hardware),
    Computer("连接电脑", Destination.Computer);

    companion object {
        /** Existing settings-root link row. P01 shortcuts own the additional destinations. */
        val links: List<SettingsEntry> = listOf(Voice, Keyboard, Developer)
    }
}

/** One-to-one typed binding from a P01 shortcut to its own settings destination. */
internal fun settingsEntryForShortcut(destination: OverviewShortcutDestination): SettingsEntry =
    when (destination) {
        OverviewShortcutDestination.SpeechMethod -> SettingsEntry.Voice
        OverviewShortcutDestination.KeyboardPrefs -> SettingsEntry.Keyboard
        OverviewShortcutDestination.TypingPrefs -> SettingsEntry.Typing
        OverviewShortcutDestination.Installation -> SettingsEntry.Installation
    }

/**
 * Destinations whose settings pages are owned by later settings issues. They keep an
 * explicit truthful unavailable page instead of an empty filtered screen or fake success.
 */
internal fun settingsDestinationUnavailableMessage(entry: SettingsEntry): String? = when (entry) {
    SettingsEntry.Voice, SettingsEntry.Keyboard, SettingsEntry.Developer -> null
    SettingsEntry.Schemes, SettingsEntry.Layout, SettingsEntry.Feedback,
    SettingsEntry.Hardware, SettingsEntry.Computer -> "当前环境无法打开键盘设置。"
    SettingsEntry.Typing -> "当前版本尚未提供打字设置。"
    SettingsEntry.Installation -> "当前版本尚未提供添加键盘步骤。"
}

@Composable
internal fun SettingsLinks(open: (SettingsEntry) -> Unit, history: () -> Unit) {
    Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
        horizontalArrangement = Arrangement.spacedBy(OpenLessTheme.tokens.spacing.card)) {
        SettingsEntry.links.forEach { entry ->
            OpenLessSemanticButton(entry.title, onClick = { open(entry) })
        }
        OpenLessSemanticButton("History", onClick = history)
    }
}
