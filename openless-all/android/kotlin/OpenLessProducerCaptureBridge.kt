package com.openless.app

/** Extension seam for native-host capture ownership; legacy Application leaves this null. */
enum class CaptureProducerSource { IME, OVERLAY }

data class CaptureProducerOwner(
    val source: CaptureProducerSource,
    val generation: Long,
    val targetEpoch: Long,
) {
    fun valid() = generation > 0 && targetEpoch >= 0
}

interface OpenLessProducerCaptureBridge {
    fun updateOwner(owner: CaptureProducerOwner, active: Boolean, attached: Boolean, sensitive: Boolean)
    /** Enqueues a bounded producer command; ok=true does not imply recording started. */
    fun command(owner: CaptureProducerOwner, json: String): String
    fun revokeOwner(owner: CaptureProducerOwner)
    fun observe(owner: CaptureProducerOwner, callback: (String) -> Unit): AutoCloseable =
        throw UnsupportedOperationException("Producer observation is not implemented")
}
interface OpenLessProducerCaptureOwner { val producerCaptureBridge: OpenLessProducerCaptureBridge }
