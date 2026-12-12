package com.openless.app

/** Confined to the Rime queue. An interrupted/throwing host call is never replayable. */
internal class RimeDelivery {
    enum class Phase { PendingHost, HostAppliedAwaitingAck, Acked, Unknown }
    var phase = Phase.Acked
        private set
    var draft = ""
        private set
    private var owner = ""
    fun stage(text: String, session: String = "") {
        check(phase == Phase.Acked)
        if (text.isEmpty()) return
        draft = text
        owner = session
        phase = Phase.PendingHost
    }
    fun drain(session: String, deliver: (String) -> Boolean, ack: () -> Unit) {
        check(phase != Phase.Unknown) { "Editor outcome unknown" }
        if (phase == Phase.PendingHost) {
            phase = Phase.Unknown
            if (!deliver(draft)) {
                phase = Phase.PendingHost
                error("Editor write rejected")
            }
            phase = Phase.HostAppliedAwaitingAck
        }
        if (phase == Phase.HostAppliedAwaitingAck) {
            if (owner.isNotEmpty() && owner == session) ack()
            reset()
        }
    }
    fun reset() { draft = ""; owner = ""; phase = Phase.Acked }
}

internal data class RimeCandidateToken(val session: String, val epoch: Long, val revision: Long,
    val index: Int, val text: String, val source: String, val start: Int?, val end: Int?)
