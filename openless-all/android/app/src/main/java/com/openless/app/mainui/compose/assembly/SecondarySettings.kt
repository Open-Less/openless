package com.openless.app.mainui.compose.assembly

import androidx.compose.foundation.layout.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Modifier
import com.openless.app.mainui.compose.designsystem.OpenLessEmptyState
import com.openless.app.mainui.compose.designsystem.OpenLessSemanticButton
import com.openless.app.mainui.compose.secondary.settings.*

internal enum class PreviewStatus(val message: String) {
    Preview("Voice, keyboard and pipeline previews only. Changes are not applied."),
    ModelUnavailable("Model verification unavailable. Preview not applied."),
    ProviderUnavailable("Provider changes unavailable. Nothing was saved."),
    PermissionGranted("Microphone permission granted. Preview not applied."),
    PermissionDenied("Microphone permission denied. Retry or check system settings."),
    PermissionUnavailable("Cannot request microphone permission. Check system settings."),
}

internal enum class SettingsSurface { Sections, Capture, Editor, Picker }

internal class SettingsSession(modelId: Long, credentialId: Long, surface: SettingsSurface) {
    // Only request fences survive recreation. Never promote a preview to a committed snapshot.
    var state by mutableStateOf(restoreSettingsSecondary(SettingsSecondaryUiState().persisted().copy(
        nextModelCheckRequestId = modelId,
        nextCredentialValidationRequestId = credentialId,
    )))
        private set
    var status by mutableStateOf(PreviewStatus.Preview)

    init {
        // Restore only where the user was, never the contents of the editor.
        if (surface == SettingsSurface.Capture) {
            state = reduceSettingsSecondary(state, SettingsSecondaryIntent.OpenCaptureMethodPortal).state
        }
        if (surface == SettingsSurface.Editor || surface == SettingsSurface.Picker) {
            state = reduceSettingsSecondary(state, SettingsSecondaryIntent.OpenProviderConfiguration(null)).state
            if (surface == SettingsSurface.Picker) {
                state = reduceSettingsSecondary(state, SettingsSecondaryIntent.OpenProviderPicker).state
            }
        }
    }

    fun dispatch(intent: SettingsSecondaryIntent, microphone: () -> Unit) {
        val before = state
        val step = reduceSettingsSecondary(before, intent)
        val next = step.state
        // SettingsToast announces a save; only show inline results from these partial capabilities.
        state = when (val effect = step.effect) {
            null -> next
            is SettingsSecondaryEffect.AutoSave -> {
                if (intent is SettingsSecondaryIntent.ToggleProvider) {
                    status = PreviewStatus.ProviderUnavailable
                    before
                } else {
                    status = PreviewStatus.Preview
                    next
                }
            }
            is SettingsSecondaryEffect.DeleteProvider, is SettingsSecondaryEffect.RestoreProvider -> {
                status = PreviewStatus.ProviderUnavailable
                before
            }
            is SettingsSecondaryEffect.CheckVoiceModel -> {
                status = PreviewStatus.ModelUnavailable
                reduceSettingsSecondary(next, SettingsSecondaryIntent.ModelCheckCompleted(
                    effect.request.requestId, effect.request.engine,
                    SettingsSecondaryModelCheckOutcome.Failed("Model check unavailable"),
                )).state
            }
            is SettingsSecondaryEffect.Platform -> when (val request = effect.intent) {
                SettingsSecondaryPlatformIntent.RequestMicrophonePermission -> {
                    microphone()
                    next
                }
                is SettingsSecondaryPlatformIntent.ValidateProviderCredential -> {
                    // Its attached auto-save is conditional on validation, never a storage request here.
                    status = PreviewStatus.ProviderUnavailable
                    reduceSettingsSecondary(next, SettingsSecondaryIntent.CredentialValidationCompleted(
                        request.requestId, request.draft,
                        SettingsSecondaryCredentialOutcome.Rejected("Validation unavailable. Nothing was saved."),
                    )).state
                }
            }
        }.copy(toast = null)
    }
}

private fun unavailableDestinationTitle(entry: SettingsEntry): String = when (entry) {
    SettingsEntry.Typing -> "打字设置"
    SettingsEntry.Installation -> "添加键盘"
    else -> entry.title
}

/**
 * Settings pages owned by later settings issues have no implementation at the pinned
 * base. The typed destination still pushes, owns its own back action and reports the
 * gap truthfully instead of showing an empty search result or a fake success state.
 */
@Composable
private fun UnavailableSettingsDestination(entry: SettingsEntry, message: String, close: () -> Unit) {
    ChildPage(onBack = close, popsPage = true) {
        OpenLessEmptyState(
            title = unavailableDestinationTitle(entry),
            message = message,
            modifier = Modifier.fillMaxWidth(),
        )
    }
}

@Composable
internal fun SecondarySettings(entry: SettingsEntry, returnToViews: () -> Unit, close: () -> Unit) {
    val unavailableMessage = settingsDestinationUnavailableMessage(entry)
    if (unavailableMessage != null) {
        UnavailableSettingsDestination(entry, unavailableMessage, close)
        return
    }
    var modelId by rememberSaveable { mutableLongStateOf(0L) }
    var credentialId by rememberSaveable { mutableLongStateOf(0L) }
    var query by remember(entry) { mutableStateOf(entry.title) }
    var surface by rememberSaveable { mutableStateOf(SettingsSurface.Sections) }
    val session = remember { SettingsSession(modelId, credentialId, surface) }
    val microphone = rememberMicrophoneRequest { session.status = it }
    fun send(intent: SettingsSecondaryIntent) {
        session.dispatch(intent, microphone)
        surface = when (session.state.overlay) {
            SettingsSecondaryOverlay.None -> SettingsSurface.Sections
            SettingsSecondaryOverlay.CaptureMethodPortal -> SettingsSurface.Capture
            is SettingsSecondaryOverlay.ProviderConfiguration -> SettingsSurface.Editor
            is SettingsSecondaryOverlay.ProviderPickerPortal -> SettingsSurface.Picker
        }
        modelId = session.state.nextModelCheckRequestId
        credentialId = session.state.nextCredentialValidationRequestId
    }
    // The explicit candidate is debug-only. Keep rollback one level below Developer,
    // separate from both the product chrome and the host's failure recovery.
    var renderer by rememberSaveable(entry) { mutableStateOf(false) }
    val developer = entry == SettingsEntry.Developer
    val overlay = session.state.isOverlayOpen
    val clearQuery = query != entry.title && query.isNotEmpty()
    ShellLevel(open = developer && renderer && !overlay, push = true, source = {
        ChildPage(
            onBack = {
                when {
                    session.state.overlay is SettingsSecondaryOverlay.ProviderPickerPortal ->
                        send(SettingsSecondaryIntent.CancelProviderPicker)
                    session.state.isOverlayOpen -> send(SettingsSecondaryIntent.CloseOverlay)
                    clearQuery -> query = entry.title
                    else -> close()
                }
            },
            popsPage = !overlay && !clearQuery,
            actions = {
                if (developer && !overlay) {
                    OpenLessSemanticButton("Debug renderer", onClick = { renderer = true })
                }
            },
        ) {
            Feedback(session.status.message)
            SettingsSecondaryScreen(
                state = session.state,
                query = query,
                onQueryChange = { query = settingsSecondaryBoundedQuery(it) },
                onIntent = ::send,
                modifier = Modifier.weight(1f),
            )
        }
    }) {
        ChildPage(onBack = { renderer = false }, popsPage = true) {
            OpenLessSemanticButton("Return to Views", onClick = returnToViews)
        }
    }
}
