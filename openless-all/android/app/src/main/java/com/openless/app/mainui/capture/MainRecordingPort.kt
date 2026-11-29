package com.openless.app.mainui.capture

/** Immutable process-owned recording state. A backend lifecycle flag is not capture availability. */
enum class MainRecordingPhase { IDLE, PREPARING, STARTING, RECORDING, PROCESSING, COMPLETED, ERROR }

data class MainRecordingState(
    val phase: MainRecordingPhase = MainRecordingPhase.IDLE,
    val available: Boolean = false,
    val sessionId: String? = null,
    val level: Float = 0f,
    val rawText: String = "",
    val finalText: String = "",
    val error: String = ""
)

/**
 * Process controller boundary, called on main. Only explicit gestures start/stop/cancel.
 * observe must deliver a current snapshot and future immutable snapshots on main;
 * closing one observer never cancels global recording. Visibility tokens are opaque
 * identities, not Activity references, and leaving visibility is not a cancel gesture.
 */
interface MainRecordingPort {
    fun setVisible(uiToken: Any, visible: Boolean)
    fun startFromUserGesture()
    fun stopFromUserGesture()
    fun cancelFromUserGesture()
    fun observe(listener: (MainRecordingState) -> Unit): AutoCloseable
}

interface MainRecordingOwner { val mainRecording: MainRecordingPort }
