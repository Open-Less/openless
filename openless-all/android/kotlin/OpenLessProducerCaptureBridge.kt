package com.openless.app

/** Native-host extension seam. The legacy Android/Tauri Application does not
 * implement this owner, so its existing JNI path stays unchanged during migration.
 * This file itself deliberately has no dependency on the new native UI module.
 */
enum class CaptureProducerSource { IME, OVERLAY }

data class CaptureProducerOwner(
    val source: CaptureProducerSource,
    val generation: Long,
    val targetEpoch: Long,
) {
    fun valid() = generation > 0 && targetEpoch >= 0
}

interface OpenLessProducerCaptureBridge {
    /** Main-thread lifecycle evidence from the actual service/target, never Intent extras. */
    fun updateOwner(owner: CaptureProducerOwner, active: Boolean, attached: Boolean, sensitive: Boolean)
    /** Bounded admission only. ok=true means enqueued, never actual recording.
     * Real Core session identities arrive through existing scoped IME/overlay callbacks.
     */
    fun command(owner: CaptureProducerOwner, json: String): String
    /** Revoke this exact generation and target only; never cancel the latest global session. */
    fun revokeOwner(owner: CaptureProducerOwner)
    /** Overlay-only scoped request/actual-session acknowledgements. */
    fun observe(owner: CaptureProducerOwner, callback: (String) -> Unit): AutoCloseable =
        throw UnsupportedOperationException("Producer observation is not implemented")
}
interface OpenLessProducerCaptureOwner { val producerCaptureBridge: OpenLessProducerCaptureBridge }
