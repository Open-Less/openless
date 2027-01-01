package com.openless.app

internal enum class ImeVoiceFrameAction {
    EXTERNAL, IGNORE, RECORDING, PROCESSING, WAIT_RESULT, EXTERNALLY_COMPLETED, CANCELLED, ERROR,
}

internal object ImeVoiceFramePolicy {
    fun canApplyQueuedStartActions(bufferedState: String?): Boolean = bufferedState !in setOf(
        "transcribing", "polishing", "done", "cancelled", "error",
    )

    fun resolve(
        ownsRequest: Boolean,
        captureEnded: Boolean,
        state: String,
        stopSubmitted: Boolean = captureEnded,
    ): ImeVoiceFrameAction {
        if (!ownsRequest) return ImeVoiceFrameAction.EXTERNAL
        return when (state) {
            "recording" -> if (captureEnded) ImeVoiceFrameAction.IGNORE else ImeVoiceFrameAction.RECORDING
            "transcribing", "polishing" -> ImeVoiceFrameAction.PROCESSING
            "done" -> if (stopSubmitted) ImeVoiceFrameAction.WAIT_RESULT else ImeVoiceFrameAction.EXTERNALLY_COMPLETED
            "cancelled" -> ImeVoiceFrameAction.CANCELLED
            "error" -> ImeVoiceFrameAction.ERROR
            else -> ImeVoiceFrameAction.IGNORE
        }
    }
}
