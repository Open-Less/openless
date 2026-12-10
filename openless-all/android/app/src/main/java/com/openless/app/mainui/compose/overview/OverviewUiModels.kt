package com.openless.app.mainui.compose.overview

import androidx.compose.runtime.Immutable
import com.openless.app.mainui.capture.MainRecordingState
import com.openless.app.mainui.screens.NativeActivityDay
import com.openless.app.mainui.screens.NativeMainCapabilities
import com.openless.app.mainui.screens.NativeScreenData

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
    data class Loaded(val metrics: OverviewActivityMetrics) : OverviewActivityState
    data class Error(val message: String, val canRetry: Boolean = true) : OverviewActivityState
}

@Immutable
class OverviewActivityMetrics private constructor(
    val count: Long,
    val chars: Long,
    val durationMs: Long,
) {
    companion object {
        fun from(count: Long, chars: Long, durationMs: Long): OverviewActivityMetrics? =
            if (count in 0..MAX_ACTIVITY_COUNT &&
                chars in 0..MAX_ACTIVITY_CHARS &&
                durationMs in 0..MAX_ACTIVITY_DURATION_MS
            ) {
                OverviewActivityMetrics(count, chars, durationMs)
            } else {
                null
            }
    }

    override fun equals(other: Any?): Boolean = other is OverviewActivityMetrics &&
        count == other.count && chars == other.chars && durationMs == other.durationMs

    override fun hashCode(): Int = 31 * (31 * count.hashCode() + chars.hashCode()) + durationMs.hashCode()

    override fun toString(): String = "OverviewActivityMetrics(count=$count, chars=$chars, durationMs=$durationMs)"
}

internal const val MAX_ACTIVITY_COUNT = 1_000_000_000L
internal const val MAX_ACTIVITY_CHARS = 1_000_000_000L
internal const val MAX_ACTIVITY_DURATION_MS = 86_400_000L
internal const val MAX_HISTORY_COUNT = 1_000_000_000L

/** Reuses the existing 200 Unicode code-point display policy; this is not grapheme-safe. */
internal fun overviewDisplayPreview(text: String): String = NativeScreenData.preview(text)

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