package com.openless.app

import java.util.concurrent.CompletableFuture
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.Semaphore
import java.util.concurrent.ThreadPoolExecutor
import java.util.concurrent.TimeUnit

/** Testable parsed transport. Implementations must not log configuration, frames or replies. */
interface ImeActorTransport {
    fun create(configJson: String): String // canonical handle, parsed by the native facade
    fun dispatch(handle: String, frame: String): String // opaque native JSON envelope
    fun destroy(handle: String): String
}

/** Opt-in only. One bounded FIFO execution domain, never JNI on the caller/UI thread.
 * Transport request sequence numbers remain the caller's responsibility; no frame retagging.
 * Owner MUST call destroy. Native registry remains the final isolation/destruction barrier.
 */
class ImeActorBridge(
    private val enabled: Boolean = false,
    private val transportFactory: () -> ImeActorTransport
) {
    private enum class State { NEW, OPENING, OPEN, FAILED, CLOSING, CLOSED }
    private var state = State.NEW
    private var handle: String? = null // worker-only
    private var transport: ImeActorTransport? = null // worker-only, lazy: disabled never loads JNI
    private val budget = Semaphore(32)
    private val worker = if (enabled) ThreadPoolExecutor(1, 1, 0L, TimeUnit.MILLISECONDS,
        LinkedBlockingQueue<Runnable>(33), { task -> Thread(task, "OpenLessImeActor").apply { isDaemon = true } }) else null
    private var closing: CompletableFuture<String>? = null

    private fun <T> rejected(message: String): CompletableFuture<T> =
        CompletableFuture<T>().apply { completeExceptionally(IllegalStateException(message)) }

    @Synchronized fun create(configJson: String): CompletableFuture<String> {
        if (!enabled) return rejected("ime_actor_disabled")
        if (state != State.NEW) return rejected("ime_actor_lifecycle")
        if (configJson.toByteArray(Charsets.UTF_8).size > 256) return rejected("ime_actor_config_limit")
        state = State.OPENING
        return enqueue {
            try {
                val native = transportFactory()
                transport = native
                val created = native.create(configJson)
                require(Regex("[1-9][0-9]{0,19}").matches(created)) { "ime_actor_invalid_handle" }
                handle = created
                synchronized(this) { if (state == State.OPENING) state = State.OPEN }
                created
            } catch (error: Throwable) {
                synchronized(this) { if (state == State.OPENING) state = State.FAILED }
                throw error
            }
        }
    }

    @Synchronized fun dispatchJson(frame: String): CompletableFuture<String> {
        if (!enabled) return rejected("ime_actor_disabled")
        if (state != State.OPEN && state != State.OPENING) return rejected("ime_actor_lifecycle")
        if (frame.toByteArray(Charsets.UTF_8).size > 16 * 1024 * 1024) return rejected("ime_actor_frame_limit")
        return enqueue {
            val id = handle ?: error("ime_actor_create_failed")
            transport!!.dispatch(id, frame)
        }
    }

    /** Reserved terminal queue slot: accepted work drains before native destroy, never joins UI. */
    @Synchronized fun destroy(): CompletableFuture<String> {
        closing?.let { return it }
        if (!enabled) return rejected("ime_actor_disabled")
        state = State.CLOSING
        val result = CompletableFuture<String>()
        closing = result
        worker!!.execute {
            try {
                val id = handle
                val response = if (id == null) "{\"ok\":true}" else transport!!.destroy(id)
                handle = null; transport = null
                synchronized(this) { state = State.CLOSED }
                worker.shutdown()
                result.complete(response)
            } catch (error: Throwable) {
                // Preserve ownership on failed native cleanup; dispatch stays disabled and
                // the owner can retry destroy without losing/leaking the opaque handle.
                synchronized(this) { state = State.FAILED; closing = null }
                result.completeExceptionally(error)
            }
        }
        return result
    }

    private fun <T> enqueue(action: () -> T): CompletableFuture<T> {
        if (!budget.tryAcquire()) return rejected("ime_actor_busy")
        val future = CompletableFuture<T>()
        try {
            worker!!.execute {
                try { future.complete(action()) }
                catch (error: Throwable) { future.completeExceptionally(error) }
                finally { budget.release() }
            }
        } catch (error: Throwable) { budget.release(); future.completeExceptionally(error) }
        return future
    }
}
