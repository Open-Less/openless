package com.openless.app

import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

/** Fail closed if complete editor evidence is unavailable or has changed. */
internal data class ImeClipboardEditorSnapshot(
    val text: String,
    val start: Int,
    val end: Int,
    val composingStart: Int,
    val composingEnd: Int,
    val revision: Long,
)

/** UI-owned slot; cancellation wakes the worker but does not release admission early. */
internal class ImeClipboardPolishGate {
    class Request {
        private val cancellation = CountDownLatch(1)
        val cancelled get() = cancellation.count == 0L
        fun cancel() = cancellation.countDown()
        fun awaitCancellation(ms: Long) = cancellation.await(ms, TimeUnit.MILLISECONDS)
    }

    private var active: Request? = null
    val busy get() = active != null
    fun begin(): Request? = if (busy) null else Request().also { active = it }
    fun cancel() { active?.cancel() }
    fun finish(request: Request): Boolean {
        if (active !== request) return false
        active = null
        return !request.cancelled
    }
}

/** One callback identity for the complete lifetime of the clipboard offer. */
internal class ImeClipboardExpiry(
    private val postDelayed: (Runnable, Long) -> Unit,
    private val remove: (Runnable) -> Unit,
    expire: () -> Unit,
) {
    private val expiry = Runnable(expire)
    fun refresh(remainingMs: Long = ImeClipOffer.TTL) {
        clear()
        postDelayed(expiry, remainingMs)
    }
    fun clear() = remove(expiry)
}
