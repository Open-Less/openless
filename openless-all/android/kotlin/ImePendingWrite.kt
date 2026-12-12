package com.openless.app

/** Worker-owned. Once dispatch starts only an explicit NOT_SENT permits another dispatch. */
internal class ImePendingWrite {
    enum class Outcome { NOT_SENT, APPLIED, UNKNOWN }
    enum class Phase { UNSENT, DISPATCHING, NEED_ACK, UNKNOWN }
    var phase = Phase.UNSENT
        private set
    var text = ""
        private set
    fun stage(value: String) {
        check(text.isEmpty())
        text = value
        phase = Phase.UNSENT
    }
    fun reset() { text = ""; phase = Phase.UNSENT }
    fun flush(send: (String) -> Outcome, ack: () -> Unit = {}) {
        if (text.isEmpty()) return
        if (phase == Phase.UNSENT) {
            phase = Phase.DISPATCHING
            phase = when (runCatching { send(text) }.getOrDefault(Outcome.UNKNOWN)) {
                Outcome.NOT_SENT -> Phase.UNSENT
                Outcome.APPLIED -> Phase.NEED_ACK
                Outcome.UNKNOWN -> Phase.UNKNOWN
            }
        }
        check(phase == Phase.NEED_ACK) { "Editor delivery not confirmed" }
        ack()
        reset()
    }
}

internal data class ImeRangeTicket(val epoch: Long, val session: String, val engine: Long,
    val revision: Long, val offset: Int, val publication: Long) {
    fun accepts(response: org.json.JSONObject) = response.optLong("revision", -1) == revision &&
        response.optInt("candidateOffset", -1) == offset
}
