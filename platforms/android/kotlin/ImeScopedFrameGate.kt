package com.openless.app

/** Capsule status frame; non-blank sessionId is treated as an opaque identifier. */
internal data class ImeCapsuleFrame(
    val sessionId: String?,
    val state: String,
    val message: String?,
    val level: Float,
)

internal enum class ImeFrameDisposition {
    /** 与当前 owner 已绑定 id 精确一致：只有这种帧可以改自己的业务 flags/RMS。 */
    OWNED,

    /** 无 owner：帧来自外部（其他入口/悬浮球/热键），不得授权本入口动作。 */
    EXTERNAL,

    /** 有 owner 但尚未 bind：按 id 保留最新帧（有界），等 started 后 bind 再 flush。 */
    BUFFERED,

    /** 有 owner 且已绑定另一个 id：别的会话的帧，不得影响本入口。 */
    FOREIGN,

    /** 有 owner 但帧不带 id：无法归属，不得据此改 flags/RMS。 */
    UNIDENTIFIED,

    /** 该 id 已退休（本入口结束/取消过，或外部已知结束）：迟到帧，丢弃。 */
    STALE,
}

/** Session-scoped frame gate filtering broadcast capsule frames to the active IME request. */
internal class ImeScopedFrameGate(
    bufferLimit: Int = 4,
    retiredLimit: Int = 8,
) {
    private val bufferLimit: Int = bufferLimit.coerceAtLeast(1)
    private val retiredLimit: Int = retiredLimit.coerceAtLeast(1)

    private val buffer = LinkedHashMap<String, ImeCapsuleFrame>()
    private val retired = LinkedHashSet<String>()

    private var owner: ImeRequestOwner? = null
    private var boundSessionId: String? = null

    val bufferedCount: Int get() = buffer.size

    val retiredCount: Int get() = retired.size

    fun begin(owner: ImeRequestOwner) {
        retireInternal(boundSessionId)
        boundSessionId = null
        buffer.clear()
        this.owner = owner
    }

    /** Binds [owner] to [sessionId] and returns its latest buffered frame, if any. */
    fun bind(owner: ImeRequestOwner, sessionId: String): ImeCapsuleFrame? {
        val current = this.owner ?: return null
        if (current != owner) return null
        if (!isKnownId(sessionId)) return null
        if (isRetired(sessionId)) return null
        val existing = boundSessionId
        if (existing != null && existing != sessionId) return null
        boundSessionId = sessionId
        val frame = buffer[sessionId]
        buffer.clear()
        return frame
    }

    /** Returns true if [owner] is bound to the active non-retired [sessionId]. */
    fun isBound(owner: ImeRequestOwner, sessionId: String): Boolean {
        if (owner != this.owner) return false
        if (!isKnownId(sessionId)) return false
        if (isRetired(sessionId)) return false
        return boundSessionId == sessionId
    }

    fun accept(frame: ImeCapsuleFrame): ImeFrameDisposition {
        val sessionId = frame.sessionId
        if (isKnownId(sessionId) && isRetired(sessionId!!)) return ImeFrameDisposition.STALE

        val current = owner ?: return ImeFrameDisposition.EXTERNAL
        if (!isKnownId(sessionId)) return ImeFrameDisposition.UNIDENTIFIED

        val id = sessionId!!
        val bound = boundSessionId
        return when {
            bound == null -> {
                bufferFrame(id, frame)
                ImeFrameDisposition.BUFFERED
            }
            bound == id -> ImeFrameDisposition.OWNED
            else -> ImeFrameDisposition.FOREIGN
        }
    }

    fun finish(owner: ImeRequestOwner?) {
        if (owner == null) return
        if (owner != this.owner) return
        retireInternal(boundSessionId)
        boundSessionId = null
        buffer.clear()
        this.owner = null
    }

    /** Retires an externally ended [sessionId] unless it is currently active. */
    fun retire(sessionId: String) {
        if (!isKnownId(sessionId)) return
        if (sessionId == boundSessionId) return
        retireInternal(sessionId)
        buffer.remove(sessionId)
    }

    private fun bufferFrame(id: String, frame: ImeCapsuleFrame) {
        buffer.remove(id)
        buffer[id] = frame
        while (buffer.size > bufferLimit) {
            val iterator = buffer.keys.iterator()
            if (!iterator.hasNext()) break
            iterator.next()
            iterator.remove()
        }
    }

    private fun retireInternal(sessionId: String?) {
        if (!isKnownId(sessionId)) return
        val id = sessionId!!
        retired.remove(id)
        retired.add(id)
        while (retired.size > retiredLimit) {
            val iterator = retired.iterator()
            if (!iterator.hasNext()) break
            iterator.next()
            iterator.remove()
        }
    }

    private fun isRetired(sessionId: String): Boolean = retired.contains(sessionId)

    private fun isKnownId(sessionId: String?): Boolean = sessionId != null && sessionId.isNotBlank()
}
