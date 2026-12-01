package com.openless.app

import java.util.UUID

/** Overlay request ownership only. Does not grant microphone permission, promote
 * services, infer recorder release, or control the latest global Core session. */
internal class OverlayProducerBinding(val owner: CaptureProducerOwner, private val nextRequest: () -> Long) {
    data class Command(
        val action: String,
        val requestId: Long,
        val sessionId: String? = null,
        val translation: Boolean = false,
        val quickNote: Boolean = false,
        val raw: Boolean? = null,
    )
    enum class Frame { OWN, MIRROR, IGNORE }
    var requestId: Long = 0
        private set
    var sessionId: String? = null
        private set
    var active = false
        private set
    var ending = false
        private set
    private var revoked = false
    private var pendingEnd: Command? = null
    private var endSent = false
    private val retired = LinkedHashSet<String>()

    init { require(owner.valid() && owner.source == CaptureProducerSource.OVERLAY) }

    fun start(translation: Boolean = false): Command? {
        if (revoked || active) return null
        val id = nextRequest()
        require(id > 0)
        requestId = id
        sessionId = null
        active = true
        ending = false
        pendingEnd = null
        endSent = false
        return Command("start", id, translation = translation)
    }

    /** A stop before actual session acknowledgement is remembered, never sent
     * against a guessed/global session. Cancellation may retire an unbound request. */
    fun end(cancel: Boolean = false, translation: Boolean = false, quickNote: Boolean = false, raw: Boolean? = null): Command? {
        if (revoked || !active) return null
        if (ending && (!cancel || pendingEnd?.action == "cancel")) return null
        ending = true
        val command = Command(if (cancel) "cancel" else "stop", requestId, sessionId, translation, quickNote, raw)
        pendingEnd = command
        if (sessionId == null && !cancel) return null
        endSent = true
        return command
    }

    fun auxiliary(action: String): Command? {
        require(action == "style" || action == "voice_edit")
        if (revoked || !active || ending || sessionId == null) return null
        return Command(action, requestId, sessionId)
    }

    /** null means no pending command, not failed acknowledgement. Check owns(). */
    fun started(request: Long, session: String): Command? {
        if (revoked || !active || request != requestId || !canonical(session) || retired.contains(session)) return null
        if (sessionId != null && sessionId != session) return null
        sessionId = session
        val pending = pendingEnd
        if (pending != null && !endSent) {
            endSent = true
            return pending.copy(sessionId = session)
        }
        return null
    }

    fun owns(request: Long, session: String): Boolean =
        !revoked && active && request == requestId && sessionId == session

    fun terminal(request: Long, session: String?): Boolean {
        if (revoked || !active || request != requestId) return false
        if (sessionId != null && session != sessionId) return false
        if (session != null && !canonical(session)) return false
        (sessionId ?: session)?.let { retire(it) }
        active = false
        ending = false
        pendingEnd = null
        endSent = false
        sessionId = null
        return true
    }

    /** Admission rejection only; must not retire a session already acknowledged. */
    fun rejected(request: Long): Boolean = if (sessionId == null) terminal(request, null) else false

    fun classify(session: String?): Frame = when {
        revoked || session == null || !canonical(session) || retired.contains(session) -> Frame.IGNORE
        active && sessionId == session -> Frame.OWN
        active -> Frame.IGNORE // foreign frames cannot shadow our pending/bound request
        else -> Frame.MIRROR
    }

    fun revoke() {
        sessionId?.let { retire(it) }
        revoked = true
        active = false
        ending = false
        pendingEnd = null
        endSent = false
        sessionId = null
    }
    private fun retire(session: String) {
        retired.add(session)
        if (retired.size > 64) retired.remove(retired.first())
    }
    private fun canonical(value: String): Boolean = value.length == 36 &&
        runCatching { UUID.fromString(value).toString() == value }.getOrDefault(false)
}
