package com.openless.app.mainui.compose.overview

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import com.openless.app.mainui.capture.MainRecordingPhase
import com.openless.app.mainui.compose.designsystem.OpenLessComponentState
import com.openless.app.mainui.compose.designsystem.OpenLessSemanticButton
import com.openless.app.mainui.compose.designsystem.OpenLessTheme

@Composable
fun OverviewRecordingCard(
    state: OverviewUiState,
    onIntent: (OverviewIntent) -> Unit,
    modifier: Modifier = Modifier,
) {
    val tokens = OpenLessTheme.tokens
    val recording = state.recording
    val rawPreview = overviewTranscriptPreview(recording.rawText)
    val finalPreview = overviewTranscriptPreview(recording.finalText)
    val result = overviewCopyResult(recording.rawText, recording.finalText)
    val nativeReady = state.capability is OverviewCapabilityState.Available &&
        state.capture is OverviewCaptureState.Connected && recording.available
    val busy = recording.phase in setOf(
        MainRecordingPhase.PREPARING,
        MainRecordingPhase.STARTING,
        MainRecordingPhase.PROCESSING,
    )
    val live = recording.phase == MainRecordingPhase.RECORDING
    val idle = recording.phase in setOf(
        MainRecordingPhase.IDLE,
        MainRecordingPhase.COMPLETED,
        MainRecordingPhase.ERROR,
    )
    val permissionGranted = state.permission is OverviewPermissionState.Granted ||
        state.permission is OverviewPermissionState.GrantedWithTapAgain
    val primaryEnabled = nativeReady && state.permission != OverviewPermissionState.Pending &&
        (idle || live) && !busy
    val primaryLabel = when {
        live -> "Stop recording"
        state.permission is OverviewPermissionState.Denied && nativeReady -> "Enable microphone"
        nativeReady -> "Start recording"
        else -> "Recording unavailable"
    }
    val primaryIntent = when {
        live -> OverviewIntent.StopRecording
        state.permission is OverviewPermissionState.Denied -> OverviewIntent.RequestMicrophonePermission
        else -> OverviewIntent.StartRecording
    }
    val status = when {
        state.backend is OverviewBackendState.Connecting -> "Connecting to native data service…"
        state.backend is OverviewBackendState.Error -> overviewErrorDisplay(
            (state.backend as OverviewBackendState.Error).message,
            "Native data service unavailable.",
        )
        state.capability is OverviewCapabilityState.Unavailable -> overviewErrorDisplay(
            state.capability.reason,
            "In-app dictation is unavailable.",
        )
        state.capture is OverviewCaptureState.Unavailable -> overviewErrorDisplay(
            state.capture.reason,
            "The recording controller is not connected.",
        )
        !recording.available -> overviewErrorDisplay(recording.error, "Recording service is not ready.")
        state.permission is OverviewPermissionState.Pending -> "Waiting for microphone permission. Tap Start again after allowing it."
        state.permission is OverviewPermissionState.Denied -> "The first tap only requests microphone permission; recording will not start automatically."
        state.permission is OverviewPermissionState.GrantedWithTapAgain -> "Permission granted. Tap Start recording again."
        else -> when (recording.phase) {
            MainRecordingPhase.IDLE -> "Tap to start recording"
            MainRecordingPhase.PREPARING -> "Preparing recording…"
            MainRecordingPhase.STARTING -> "Starting microphone…"
            MainRecordingPhase.RECORDING -> "Recording"
            MainRecordingPhase.PROCESSING -> "Recognizing and processing…"
            MainRecordingPhase.COMPLETED -> "Completed. Results were not inserted into an external editor."
            MainRecordingPhase.ERROR -> overviewErrorDisplay(
                recording.error,
                "Recording did not complete. You can start again.",
            )
        }
    }
    Column(
        modifier = modifier
            .fillMaxWidth()
            .padding(tokens.spacing.card)
            .testTag("overview.recording.card")
            .semantics { contentDescription = "Voice input" },
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        BasicText("Voice input", style = tokens.typography.body)
        BasicText(status, style = tokens.typography.footnote)
        if (live) {
            val level = if (recording.level.isFinite()) recording.level.coerceIn(0f, 1f) else 0f
            BasicText("Input level ${(level * 100).toInt()}%", style = tokens.typography.footnote)
        }
        Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            OpenLessSemanticButton(
                label = primaryLabel,
                state = OpenLessComponentState(enabled = primaryEnabled),
                modifier = Modifier.testTag("overview.recording.primary"),
                onClick = { onIntent(primaryIntent) },
            )
            if (busy || live) {
                OpenLessSemanticButton(
                    label = "Cancel recording",
                    state = OpenLessComponentState(enabled = nativeReady),
                    modifier = Modifier.testTag("overview.recording.cancel"),
                    onClick = { onIntent(OverviewIntent.CancelRecording) },
                )
            }
        }
        if (rawPreview != null) BasicText(
            "Original\n$rawPreview",
            style = tokens.typography.body,
        )
        if (finalPreview != null) BasicText(
            "Result\n$finalPreview",
            style = tokens.typography.body,
        )
        if (result != null) {
            OpenLessSemanticButton(
                label = "Copy result",
                state = OpenLessComponentState(enabled = !busy && !live),
                modifier = Modifier.testTag("overview.recording.copy"),
                onClick = { onIntent(OverviewIntent.CopyResult(result)) },
            )
        }
    }
}