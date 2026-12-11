package com.openless.app.mainui.compose.screens.settings

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import com.openless.app.mainui.compose.foundation.OpenLessComponentState
import com.openless.app.mainui.compose.foundation.OpenLessSemanticAction
import com.openless.app.mainui.compose.foundation.OpenLessTheme

object SettingsSemantics {
    const val ROOT = "settings.screen"
    const val RETENTION_INPUT = "settings.retention-days"
    const val DEBUG_AUDIO = "settings.debug-audio"
    const val SAVE = "settings.save"
    const val FEEDBACK = "settings.feedback"
    const val LOAD = "settings.loading"
    const val ERROR = "settings.error"
    const val UNAVAILABLE = "settings.unavailable"

    fun theme(mode: SettingsThemeMode): String = "settings.theme.${mode.wireValue}"
}

@Composable
fun SettingsScreen(
    state: SettingsUiState,
    onIntent: (SettingsIntent) -> Unit,
    modifier: Modifier = Modifier,
) {
    val tokens = OpenLessTheme.tokens
    Column(
        modifier = modifier
            .fillMaxWidth()
            .verticalScroll(rememberScrollState())
            .padding(tokens.spacing.page)
            .testTag(SettingsSemantics.ROOT),
        verticalArrangement = Arrangement.spacedBy(tokens.spacing.section),
    ) {
        BasicText(
            text = "Settings",
            modifier = Modifier.semantics { heading() },
            style = tokens.typography.heading,
        )

        when (val load = state.load) {
            SettingsLoadState.Loading -> BasicText(
                text = "Loading settings…",
                modifier = Modifier.testTag(SettingsSemantics.LOAD),
                style = tokens.typography.secondary,
            )
            is SettingsLoadState.Error -> SettingsError(load.message, onIntent)
            is SettingsLoadState.Unavailable -> BasicText(
                text = "Unavailable: ${load.reason}",
                modifier = Modifier.testTag(SettingsSemantics.UNAVAILABLE),
                style = tokens.typography.secondary,
            )
            is SettingsLoadState.Ready -> SettingsForm(state, load.snapshot, onIntent)
        }
    }
}

@Composable
private fun SettingsError(message: String, onIntent: (SettingsIntent) -> Unit) {
    val tokens = OpenLessTheme.tokens
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .testTag(SettingsSemantics.ERROR),
        verticalArrangement = Arrangement.spacedBy(tokens.spacing.control),
    ) {
        BasicText(text = "Could not load settings: $message", style = tokens.typography.secondary)
        OpenLessSemanticAction(
            label = "Retry",
            state = OpenLessComponentState(contentDescription = "Retry loading settings"),
            onClick = { onIntent(SettingsIntent.RetryLoad) },
        )
    }
}

@Composable
private fun SettingsForm(
    state: SettingsUiState,
    snapshot: SettingsSnapshot,
    onIntent: (SettingsIntent) -> Unit,
) {
    val tokens = OpenLessTheme.tokens
    val draft = state.draft?.takeIf { it.baseRevision == snapshot.revision }
        ?: SettingsDraft.from(snapshot)
    val retentionError = draft.validationMessage()
    val saving = state.feedback is SettingsFeedback.Saving

    Column(verticalArrangement = Arrangement.spacedBy(tokens.spacing.card)) {
        BasicText(text = "Theme", style = tokens.typography.body)
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(tokens.spacing.control),
        ) {
            SettingsThemeMode.values().forEach { mode ->
                OpenLessSemanticAction(
                    label = mode.label,
                    state = OpenLessComponentState(
                        enabled = state.canEdit,
                        selected = draft.theme == mode,
                        contentDescription = "Theme: ${mode.label}",
                    ),
                    onClick = { onIntent(SettingsIntent.SetTheme(mode)) },
                    modifier = Modifier
                        .weight(1f)
                        .testTag(SettingsSemantics.theme(mode)),
                )
            }
        }

        BasicText(text = "History retention days", style = tokens.typography.body)
        BasicTextField(
            value = draft.retentionDaysText,
            onValueChange = { onIntent(SettingsIntent.SetRetentionDaysText(it)) },
            enabled = state.canEdit,
            singleLine = true,
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
            textStyle = tokens.typography.body,
            modifier = Modifier
                .fillMaxWidth()
                .heightIn(min = tokens.spacing.touchTarget)
                .background(tokens.colors.surface, tokens.shapes.control)
                .border(1.dp, tokens.colors.outline, tokens.shapes.control)
                .semantics { contentDescription = "History retention days" }
                .testTag(SettingsSemantics.RETENTION_INPUT)
                .padding(horizontal = tokens.spacing.control, vertical = 12.dp),
        )
        if (retentionError != null) {
            BasicText(text = retentionError, style = tokens.typography.secondary)
        }

        OpenLessSemanticAction(
            label = if (draft.debugAudio) "Debug audio: On" else "Debug audio: Off",
            state = OpenLessComponentState(
                enabled = state.canEdit,
                selected = draft.debugAudio,
                contentDescription = "Retain debug audio: ${if (draft.debugAudio) "On" else "Off"}",
            ),
            onClick = { onIntent(SettingsIntent.SetDebugAudio(!draft.debugAudio)) },
            modifier = Modifier
                .fillMaxWidth()
                .testTag(SettingsSemantics.DEBUG_AUDIO),
        )

        Spacer(Modifier.height(1.dp))
        OpenLessSemanticAction(
            label = if (saving) "Saving…" else "Save settings",
            state = OpenLessComponentState(
                enabled = state.saveRequest() != null,
                busy = saving,
                contentDescription = if (saving) "Saving settings" else "Save settings",
            ),
            onClick = { onIntent(SettingsIntent.Save) },
            modifier = Modifier
                .fillMaxWidth()
                .testTag(SettingsSemantics.SAVE),
        )

        SettingsFeedbackText(state.feedback)
    }
}

@Composable
private fun SettingsFeedbackText(feedback: SettingsFeedback) {
    if (feedback is SettingsFeedback.Idle) return
    val tokens = OpenLessTheme.tokens
    val message = when (feedback) {
        SettingsFeedback.Idle -> ""
        SettingsFeedback.Saving -> "Saving settings…"
        is SettingsFeedback.Saved -> "Settings saved (revision ${feedback.revision})."
        is SettingsFeedback.Failed -> "Save failed: ${feedback.message}"
        is SettingsFeedback.RevisionConflict ->
            "Settings changed elsewhere. Reload before saving this draft."
        is SettingsFeedback.Unavailable -> "Unavailable: ${feedback.reason}"
        is SettingsFeedback.ValidationError -> feedback.message
        SettingsFeedback.NoChanges -> "No settings changes to save."
        is SettingsFeedback.Uncertain ->
            "The save may have completed. Reload before trying again."
    }
    BasicText(
        text = message,
        modifier = Modifier.testTag(SettingsSemantics.FEEDBACK),
        style = tokens.typography.secondary.copy(
            color = when (feedback) {
                is SettingsFeedback.Failed,
                is SettingsFeedback.RevisionConflict,
                is SettingsFeedback.Unavailable,
                is SettingsFeedback.ValidationError,
                SettingsFeedback.NoChanges,
                is SettingsFeedback.Uncertain -> tokens.colors.danger
                else -> tokens.colors.secondaryText
            },
        ),
    )
}
