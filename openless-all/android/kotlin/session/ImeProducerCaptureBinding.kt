package com.openless.app

/** Service-local capture identity; no JNI or permission granting lives in this adapter. */
internal class ImeProducerCaptureBinding(private val bridge: OpenLessProducerCaptureBridge?) {
    companion object {
        private val generations = java.util.concurrent.atomic.AtomicLong(0)
    }
    val generation: Long = generations.incrementAndGet().also { check(it > 0) }
    private var targetEpoch = 0L
    private var owner: CaptureProducerOwner? = null
    private var active = false
    private var attached = false
    private var sensitive = true

    fun bindTarget(knownEditor: Boolean, attached: Boolean, sensitive: Boolean) {
        if (bridge == null) return
        revoke()
        check(targetEpoch < Long.MAX_VALUE)
        owner = CaptureProducerOwner(CaptureProducerSource.IME, generation, ++targetEpoch)
        update(false, knownEditor, attached, sensitive)
    }

    fun update(active: Boolean, knownEditor: Boolean, attached: Boolean, sensitive: Boolean) {
        val target = bridge ?: return
        if (owner == null) {
            check(targetEpoch < Long.MAX_VALUE)
            owner = CaptureProducerOwner(CaptureProducerSource.IME, generation, ++targetEpoch)
        }
        this.active = active
        this.attached = attached && knownEditor
        this.sensitive = sensitive || !knownEditor
        try {
            target.updateOwner(checkNotNull(owner), active, this.attached, this.sensitive)
        } catch (_: Throwable) {
            // A broken host seam cannot make an unregistered editor eligible or
            // crash the system IME lifecycle; the next explicit bind may retry.
            revoke()
        }
    }

    fun canCapture(): Boolean = owner != null && active && attached && !sensitive

    fun command(action: String, json: String, legacy: (String) -> String): String {
        val target = bridge ?: return legacy(json)
        val identity = owner ?: return "{\"ok\":false,\"error\":\"IME target is unavailable\"}"
        if (action != "cancel" && !canCapture()) {
            return "{\"ok\":false,\"error\":\"IME target is inactive or sensitive\"}"
        }
        return target.command(identity, json)
    }

    fun revoke() {
        val identity = owner
        owner = null
        active = false
        attached = false
        sensitive = true
        if (identity != null) runCatching { bridge?.revokeOwner(identity) }
    }
}
