package com.openless.app

/**
 * UI-owned status state for the translation/polish strip. This controller
 * never writes to the host; it only decides what the strip shows.
 *
 * Polish send is one-shot: once the host confirms a successful write
 * (draft retired, sticky "已发送" status), the round is retired — the
 * status line goes blank and the send button returns to "➤" awaiting the
 * next draft, instead of lingering on "×". A failed or expired generation
 * keeps the draft untouched so the user can retry.
 */
internal class ImeToolStatusController(private val polish: Boolean) {
    /** A polish request was sent and its outcome has not been classified yet. */
    var awaiting = false
        private set

    /** Show "×" (cancel the ready preview) instead of "➤". Never set after success. */
    var cancelling = false
        private set

    private var wasBusy = false
    private var previewReady = false
    private var suppressSent = false

    /** Arm one send round. Idempotent: re-arming changes nothing. */
    fun begin() {
        if (!polish) return
        awaiting = true
        wasBusy = false
        previewReady = false
        suppressSent = false
        cancelling = false
    }

    /** The user edited the source: any stale success banner ends here. */
    fun onSourceEdited() {
        suppressSent = false
        previewReady = false
        cancelling = false
    }

    /**
     * Classify the latest studio state. Returns a status-line override, or
     * null to show [ImeStudioState.aiStatus] as-is.
     */
    fun update(state: ImeStudioState): String? {
        previewReady = polish && state.aiPreview.isNotEmpty() && !state.aiBusy
        if (!polish) {
            cancelling = false
            return null
        }
        if (state.aiBusy) {
            wasBusy = true
            cancelling = false
            return null
        }
        if (awaiting) {
            val sentConfirmed = state.aiStatus == SENT || (state.raw.isBlank() && wasBusy)
            return when {
                // Success: draft already retired by the host write. Start a
                // fresh round — blank status, no cancel cross.
                sentConfirmed && state.raw.isBlank() -> {
                    awaiting = false
                    wasBusy = false
                    suppressSent = true
                    cancelling = false
                    ""
                }
                // Preview ready, auto-apply still in flight: keep the round
                // armed so the apply outcome (success/failure) retires it.
                previewReady -> {
                    cancelling = true
                    null
                }
                // Failure/expiry: keep the draft, surface the host status.
                isFailure(state.aiStatus) || (wasBusy && state.raw.isNotBlank()) -> {
                    awaiting = false
                    wasBusy = false
                    cancelling = false
                    null
                }
                // Draft cleared by hand before any result: stand down quietly.
                state.raw.isBlank() && !wasBusy -> {
                    awaiting = false
                    cancelling = false
                    null
                }
                else -> {
                    cancelling = previewReady
                    null
                }
            }
        }
        cancelling = previewReady && state.raw.isNotBlank()
        if (state.raw.isNotBlank()) suppressSent = false
        if (suppressSent && state.raw.isBlank()) return ""
        return null
    }

    /** Busy transitions arrive without a studio render; keep only the cross honest. */
    fun updateBusy(aiBusy: Boolean) {
        if (!polish) {
            cancelling = false
            return
        }
        if (aiBusy) {
            wasBusy = true
            cancelling = false
        } else {
            cancelling = awaiting && previewReady
        }
    }

    private fun isFailure(status: String) =
        status.contains("失败") || status.contains("过期") ||
            status.contains("未写入") || status.contains("不可用") ||
            status.contains("已变化")

    private companion object {
        const val SENT = "已发送"
    }
}
