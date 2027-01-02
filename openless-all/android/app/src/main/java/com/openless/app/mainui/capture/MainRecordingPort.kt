package com.openless.app.mainui.capture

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

/** Main-thread controller boundary for process-owned recording state and gestures. */
interface MainRecordingPort {
    fun setVisible(uiToken: Any, visible: Boolean)
    fun startFromUserGesture()
    fun stopFromUserGesture()
    fun cancelFromUserGesture()
    fun observe(listener: (MainRecordingState) -> Unit): AutoCloseable
}

interface MainRecordingOwner { val mainRecording: MainRecordingPort }
