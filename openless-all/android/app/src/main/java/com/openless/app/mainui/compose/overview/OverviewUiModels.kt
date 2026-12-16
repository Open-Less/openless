package com.openless.app.mainui.compose.overview

import androidx.compose.runtime.Immutable
import com.openless.app.mainui.capture.MainRecordingState
import com.openless.app.mainui.screens.NativeActivityDay
import com.openless.app.mainui.screens.NativeMainCapabilities
import java.util.Collections
import java.util.LinkedHashSet

/** Typed backend state; connection readiness never implies capability readiness. */
sealed interface OverviewBackendState {
    data object Connecting : OverviewBackendState
    class Ready(capabilities: NativeMainCapabilities) : OverviewBackendState {
        val capabilities: NativeMainCapabilities = capabilities.defensiveCopy()

        override fun equals(other: Any?): Boolean = other is Ready && capabilities == other.capabilities
        override fun hashCode(): Int = capabilities.hashCode()
        override fun toString(): String = "Ready(capabilities=$capabilities)"
    }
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
    data class Loaded(val count: Long) : OverviewHistoryState {
        init {
            require(count in 0..MAX_HISTORY_COUNT) {
                "Retained record count must be between 0 and $MAX_HISTORY_COUNT"
            }
        }
    }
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
/** Defensive presentation window. The native store retains 731 daily rows; restore/migration paths can retain a few more, so a legitimate snapshot must never be reported as permanently unavailable. */
internal const val MAX_ACTIVITY_DAYS = 1_024
internal const val MAX_OVERVIEW_DISPLAY_CODE_POINTS = 200
/** Clipboard payload bound. Display previews stay at 200 code points; copying keeps the full result up to this defensive payload cap. */
internal const val MAX_OVERVIEW_CLIPBOARD_CODE_POINTS = 65_536
internal const val MAX_OVERVIEW_DATE_CODE_POINTS = 64

/** Bounded Unicode code-point preview; it preserves surrogate pairs but is not grapheme-safe. */
internal fun overviewDisplayPreview(text: String): String {
    return overviewCodePointPrefix(text, MAX_OVERVIEW_DISPLAY_CODE_POINTS)
}

private fun overviewCodePointPrefix(text: String, maxCodePoints: Int): String {
    var offset = 0
    var count = 0
    while (offset < text.length && count < maxCodePoints) {
        offset = text.offsetByCodePoints(offset, 1)
        count++
    }
    return text.substring(0, offset)
}

/** Returns a bounded non-blank date or null when the input is missing/oversized. */
internal fun overviewDateBoundary(text: String): String? {
    if (text.isEmpty()) return null
    var offset = 0
    var count = 0
    while (offset < text.length && count <= MAX_OVERVIEW_DATE_CODE_POINTS) {
        offset = text.offsetByCodePoints(offset, 1)
        count++
    }
    if (count > MAX_OVERVIEW_DATE_CODE_POINTS) return null
    return text.substring(0, offset).takeIf { it.isNotBlank() }
}

/** Bounded transcript normalization for display only. */
internal fun overviewTranscriptPreview(text: String): String? =
    overviewDisplayPreview(text).takeIf { it.isNotBlank() }

/**
 * Clipboard payload. Display is deliberately shortened, but a copy must carry the
 * whole recognition result; only the defensive payload cap may shorten it.
 */
internal fun overviewClipboardText(text: String): String? =
    overviewCodePointPrefix(text, MAX_OVERVIEW_CLIPBOARD_CODE_POINTS).takeIf { it.isNotBlank() }

internal fun overviewCopyResult(rawText: String, finalText: String): String? =
    overviewClipboardText(finalText) ?: overviewClipboardText(rawText)

/** Bounded, control-character-sanitized text for native error/status presentation. */
internal fun overviewErrorDisplay(text: String, fallback: String): String {
    val sanitized = overviewDisplayPreview(text).filter { character ->
        character == '\n' || character == '\t' || !character.isISOControl()
    }
    return sanitized.ifBlank { fallback }
}

private fun NativeMainCapabilities.defensiveCopy(): NativeMainCapabilities = NativeMainCapabilities(
    commands = Collections.unmodifiableSet(LinkedHashSet(commands)),
    voice = voice,
    overlay = overlay,
    readyForDistribution = readyForDistribution,
)

private fun OverviewLoadState<List<NativeActivityDay>>.boundedActivity(): OverviewLoadState<List<NativeActivityDay>> = when (this) {
    OverviewLoadState.Loading -> OverviewLoadState.Loading
    is OverviewLoadState.Error -> OverviewLoadState.Error(message, canRetry)
    is OverviewLoadState.Loaded -> {
        // The bridge does not promise newest-first ordering. Keep the work bounded,
        // but do not silently discard a target day beyond a legitimate retained store.
        val boundedInput = value.asSequence().take(MAX_ACTIVITY_DAYS + 1).toList()
        if (boundedInput.size > MAX_ACTIVITY_DAYS) {
            OverviewLoadState.Error("Activity data is unavailable.", canRetry = false)
        } else {
            OverviewLoadState.Loaded(
                Collections.unmodifiableList(
                    ArrayList(boundedInput.map { day ->
                        NativeActivityDay(
                            date = overviewDateBoundary(day.date).orEmpty(),
                            count = day.count,
                            chars = day.chars,
                            durationMs = day.durationMs,
                        )
                    })
                )
            )
        }
    }
}

/** Strictly typed input from the future host/bridge. It contains no JSON or command names. */
@Immutable
class OverviewNativeSnapshot(
    val backend: OverviewBackendState = OverviewBackendState.Connecting,
    val history: OverviewLoadState<Long> = OverviewLoadState.Loading,
    activity: OverviewLoadState<List<NativeActivityDay>> = OverviewLoadState.Loading,
    val recording: MainRecordingState = MainRecordingState(),
    val permission: OverviewPermissionState = OverviewPermissionState.Denied,
    val capture: OverviewCaptureState = OverviewCaptureState.Unavailable(
        "The recording controller is not connected."
    ),
) {
    val activity: OverviewLoadState<List<NativeActivityDay>> = activity.boundedActivity()
}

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

/**
 * P01 lower-half shortcut destinations. Four independent entries with the wireframe
 * stable ids; each one resolves to its own settings destination. Never rotate or reuse
 * a single placeholder destination for several shortcuts.
 */
enum class OverviewShortcutDestination(val stableId: String) {
    SpeechMethod("speechMethod"),
    KeyboardPrefs("keyboardPrefs"),
    TypingPrefs("typingPrefs"),
    Installation("installation"),
}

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