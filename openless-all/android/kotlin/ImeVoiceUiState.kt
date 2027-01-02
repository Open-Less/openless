package com.openless.app

/** Pure unidirectional projection from legacy voice flags to UI snapshot. */
internal enum class ImeVoicePhase { IDLE, STARTING, RECORDING, PROCESSING, SUBMITTING, DONE, CANCELLED, ERROR }

internal enum class ImeVoiceMode { DICTATION, RAW, QUICK_NOTE, CLOUD_NOTE }

internal data class ImeVoiceUiSnapshot(
    val phase: ImeVoicePhase,
    val mode: ImeVoiceMode,
    val message: String,
    val audioLevel: Float,
    val recording: Boolean,
    val processing: Boolean,
    val editorLocked: Boolean,
    val canCancel: Boolean,
    val canStart: Boolean,
)

internal fun ImeVoiceUiSnapshot.withEligibility(
    ownsRequest: Boolean,
    microphoneGranted: Boolean,
    sensitiveField: Boolean,
    foreignBusy: Boolean,
): ImeVoiceUiSnapshot = copy(
    canCancel = canCancel && ownsRequest,
    canStart = canStart && microphoneGranted && !sensitiveField && !foreignBusy,
)

internal object ImeVoiceUiProjection {

    /** Maps legacy voice state flags to [ImeVoiceUiSnapshot] with state/mode priority. */
    fun fromLegacy(
        state: String,
        recording: Boolean,
        processing: Boolean,
        cloudSubmitting: Boolean,
        raw: Boolean,
        quickNote: Boolean,
        cloud: Boolean,
        message: String,
        level: Float = 0f,
        awaitingStart: Boolean = false,
    ): ImeVoiceUiSnapshot {
        val phase = when {
            recording -> if (awaitingStart) ImeVoicePhase.STARTING else ImeVoicePhase.RECORDING
            processing -> ImeVoicePhase.PROCESSING
            cloudSubmitting -> ImeVoicePhase.SUBMITTING
            else -> terminalPhase(state)
        }
        val mode = when {
            raw -> ImeVoiceMode.RAW
            quickNote -> ImeVoiceMode.QUICK_NOTE
            cloud || cloudSubmitting -> ImeVoiceMode.CLOUD_NOTE
            else -> ImeVoiceMode.DICTATION
        }
        val audioLevel = if (recording && level.isFinite()) level.coerceIn(0f, 1f) else 0f
        return ImeVoiceUiSnapshot(
            phase = phase,
            mode = mode,
            message = message,
            audioLevel = audioLevel,
            recording = recording,
            processing = processing,
            editorLocked = recording || processing || cloudSubmitting,
            canCancel = recording || processing,
            canStart = !recording && !processing,
        )
    }

    private fun terminalPhase(state: String): ImeVoicePhase = when (state.trim().lowercase()) {
        "done" -> ImeVoicePhase.DONE
        "cancelled", "canceled" -> ImeVoicePhase.CANCELLED
        "error" -> ImeVoicePhase.ERROR
        else -> ImeVoicePhase.IDLE
    }
}

/** Ownership token `(epoch, requestId)` for a single voice request. */
internal data class ImeRequestOwner(val epoch: Long, val requestId: Long) {
    fun matches(epoch: Long, requestId: Long): Boolean =
        this.epoch == epoch && this.requestId == requestId
}
