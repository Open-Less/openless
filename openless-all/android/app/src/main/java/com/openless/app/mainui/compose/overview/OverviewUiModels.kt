package com.openless.app.mainui.compose.overview

import androidx.compose.runtime.Immutable
import com.openless.app.mainui.capture.MainRecordingState
import com.openless.app.mainui.screens.NativeActivityDay
import com.openless.app.mainui.screens.NativeMainCapabilities

/** Typed backend state; connection readiness never implies capability readiness. */
sealed interface OverviewBackendState {
    data object Connecting : OverviewBackendState
    data class Ready(val capabilities: NativeMainCapabilities) : OverviewBackendState
    data class Error(val message: String, val canRetry: Boolean = true) : OverviewBackendState
}

sealed interface OverviewCapabilityState {
    data object Unknown : OverviewCapabilityState
    data object Available : OverviewCapabilityState
    data class Unavailable(val reason: String) : OverviewCapabilityState
}

sealed interface OverviewCaptureState {
    data object Connected : OverviewCaptureState
    data class Unavailable(val reason: String) : OverviewCaptureState
}

sealed interface OverviewDistributionState {
    data object Unknown : OverviewDistributionState
    data object Ready : OverviewDistributionState
    data class Warning(val message: String) : OverviewDistributionState
}

sealed interface OverviewPermissionState {
    data object Denied : OverviewPermissionState
    data object Pending : OverviewPermissionState
    data object Granted : OverviewPermissionState
    data object GrantedWithTapAgain : OverviewPermissionState
}

sealed interface OverviewLoadState<out T> {
    data object Loading : OverviewLoadState<Nothing>
    data class Loaded<T>(val value: T) : OverviewLoadState<T>
    data class Error(val message: String, val canRetry: Boolean = true) : OverviewLoadState<Nothing>
}

sealed interface OverviewHistoryState {
    data object Loading : OverviewHistoryState
    data class Loaded(val count: Long) : OverviewHistoryState
    data class Error(val message: String, val canRetry: Boolean = true) : OverviewHistoryState
}

sealed interface OverviewActivityState {
    data object Loading : OverviewActivityState
    data object Empty : OverviewActivityState
    data class Loaded(val day: NativeActivityDay) : OverviewActivityState
    data class Error(val message: String, val canRetry: Boolean = true) : OverviewActivityState
}

/** Strictly typed input from the future host/bridge. It contains no JSON or command names. */
@Immutable
data class OverviewNativeSnapshot(
    val backend: OverviewBackendState = OverviewBackendState.Connecting,
    val history: OverviewLoadState<Long> = OverviewLoadState.Loading,
    val activity: OverviewLoadState<List<NativeActivityDay>> = OverviewLoadState.Loading,
    val recording: MainRecordingState = MainRecordingState(),
    val permission: OverviewPermissionState = OverviewPermissionState.Denied,
    val capture: OverviewCaptureState = OverviewCaptureState.Unavailable(
        "The recording controller is not connected."
    ),
)

@Immutable
data class OverviewUiState(
    val backend: OverviewBackendState = OverviewBackendState.Connecting,
    val capability: OverviewCapabilityState = OverviewCapabilityState.Unknown,
    val capture: OverviewCaptureState = OverviewCaptureState.Unavailable(
        "The recording controller is not connected."
    ),
    val permission: OverviewPermissionState = OverviewPermissionState.Denied,
    val distribution: OverviewDistributionState = OverviewDistributionState.Unknown,
    val history: OverviewHistoryState = OverviewHistoryState.Loading,
    val activity: OverviewActivityState = OverviewActivityState.Loading,
    val recording: MainRecordingState = MainRecordingState(),
)

/** User intent only. Every side effect is performed by the host/port, never by a Composable. */
sealed interface OverviewIntent {
    data object RetryStartup : OverviewIntent
    data object RetryHistory : OverviewIntent
    data object RetryActivity : OverviewIntent
    data object RequestMicrophonePermission : OverviewIntent
    data object StartRecording : OverviewIntent
    data object StopRecording : OverviewIntent
    data object CancelRecording : OverviewIntent
    data class CopyResult(val text: String) : OverviewIntent
    data object OpenHistory : OverviewIntent
    data object OpenSettings : OverviewIntent
}

/** Presentation seam for a host that may later connect the real native adapters. */
interface OverviewPort {
    fun observe(listener: (OverviewNativeSnapshot) -> Unit): AutoCloseable
    fun retryStartup()
    fun retryHistory()
    fun retryActivity()
    fun requestMicrophonePermission()
    fun startRecording()
    fun stopRecording()
    fun cancelRecording()
    fun copyResult(text: String)
    fun openHistory()
    fun openSettings()
}
EOF