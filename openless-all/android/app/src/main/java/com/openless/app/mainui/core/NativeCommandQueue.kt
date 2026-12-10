package com.openless.app.mainui.core

import java.util.concurrent.Executor
import java.util.concurrent.RejectedExecutionException
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicReference

/**
 * Screen request lifetime, independent of the process-wide IME/overlay host.
 * Native work AND decoding run on [worker]; callbacks use [delivery] (Android's
 * main executor). Invokers/decoders must not capture Activity or View objects.
 * https://developer.android.com/topic/performance/threads
 *
 * Cancellation suppresses queued work/results, never rolls back an operation
 * already granted dispatch, and never retries. This UI gate does NOT replace
 * backend authorization/session checks at the actual privileged operation.
 * Arguments/results are never logged. Cancellation clears callback references.
 */
class NativeCommandQueue(
    private val worker: Executor,
    private val delivery: Executor,
    private val invokeNative: (command: String, argsJson: String) -> String,
) {
    private val identity = Any()

    class Scope internal constructor(internal val owner: Any) {
        private val lock = Any()
        private var closed = false
        private val calls = mutableSetOf<Call>()
        val isClosed: Boolean get() = synchronized(lock) { closed }

        internal fun register(call: Call): Boolean = synchronized(lock) {
            if (closed) false else { calls.add(call); true }
        }
        internal fun begin(call: Call): Boolean = synchronized(lock) {
            !closed && call.beginDispatch()
        }
        internal fun forget(call: Call) { synchronized(lock) { calls.remove(call) } }
        internal fun deliver(call: Call, complete: () -> Unit) {
            synchronized(lock) {
                calls.remove(call)
                if (!closed) complete() else call.finishWithoutDelivery()
            }
        }
        /** Closing one screen never shuts down another scope or the backend. */
        fun close() {
            val pending = synchronized(lock) {
                if (closed) return
                closed = true
                calls.toList().also { calls.clear() }
            }
            pending.forEach { it.cancel() }
        }
    }

    abstract class Call internal constructor(private val scope: Scope) {
        private val terminal = AtomicBoolean(false)
        private val started = AtomicBoolean(false)
        private val terminalLock = Any()
        private val terminalListeners = mutableListOf<(Call) -> Unit>()
        private var terminalState = TerminalState.OPEN
        val isFinished: Boolean get() = terminal.get()
        val wasDispatched: Boolean get() = started.get()
        fun cancel() {
            val listeners = synchronized(terminalLock) {
                if (terminalState != TerminalState.OPEN) emptyList()
                else {
                    terminalState = TerminalState.UNDELIVERED
                    terminal.set(true)
                    terminalListeners.toList().also { terminalListeners.clear() }
                }
            }
            clearReceiver()
            scope.forget(this)
            listeners.forEach { it(this) }
        }
        /** Observes terminal cancellation when no result callback was delivered. */
        fun addTerminalListener(listener: (Call) -> Unit) {
            val invokeNow = synchronized(terminalLock) {
                when (terminalState) {
                    TerminalState.OPEN -> { terminalListeners.add(listener); false }
                    TerminalState.UNDELIVERED -> true
                    TerminalState.DELIVERED -> false
                }
            }
            if (invokeNow) listener(this)
        }
        internal fun beginDispatch(): Boolean =
            !terminal.get() && started.compareAndSet(false, true)
        internal fun takeDelivery(): Boolean = synchronized(terminalLock) {
            if (terminalState != TerminalState.OPEN) false
            else {
                terminalState = TerminalState.DELIVERED
                terminal.set(true)
                true
            }
        }
        internal fun finishWithoutDelivery() {
            val listeners = synchronized(terminalLock) {
                if (terminalState != TerminalState.OPEN) emptyList()
                else {
                    terminalState = TerminalState.UNDELIVERED
                    terminal.set(true)
                    terminalListeners.toList().also { terminalListeners.clear() }
                }
            }
            clearReceiver()
            listeners.forEach { it(this) }
        }
        protected abstract fun clearReceiver()

        private enum class TerminalState { OPEN, DELIVERED, UNDELIVERED }
    }

    private class Request<T>(scope: Scope, onResult: (Result<T>) -> Unit) : Call(scope) {
        // Workers retain this request, not the original screen callback itself.
        private val receiver = AtomicReference<((Result<T>) -> Unit)?>(onResult)
        override fun clearReceiver() { receiver.set(null) }
        fun complete(result: Result<T>) {
            if (takeDelivery()) {
                receiver.getAndSet(null)?.invoke(result)
            }
        }
    }

    fun openScope(): Scope = Scope(identity)
    fun submit(scope: Scope, command: String, argsJson: String, onResult: (Result<String>) -> Unit): Call =
        submitDecoded(scope, command, argsJson, { it }, onResult)

    /** Decode bounded immutable data off the UI thread; never decode into Views. */
    fun <T> submitDecoded(
        scope: Scope,
        command: String,
        argsJson: String,
        decode: (String) -> T,
        onResult: (Result<T>) -> Unit,
    ): Call {
        require(scope.owner === identity) { "Request scope belongs to another dispatcher" }
        val request = Request(scope, onResult)
        if (!scope.register(request)) { request.cancel(); return request }
        try {
            worker.execute {
                if (!scope.begin(request)) { scope.forget(request); return@execute }
                val result = try {
                    Result.success(decode(invokeNative(command, argsJson)))
                } catch (error: Exception) {
                    Result.failure(error)
                } catch (error: LinkageError) {
                    // Surface missing/ABI-incompatible bindings instead of
                    // leaving an initial loading state stuck indefinitely.
                    Result.failure(error)
                }
                post(scope, request, result)
            }
        } catch (error: RejectedExecutionException) {
            post(scope, request, Result.failure(error))
        }
        return request
    }

    private fun <T> post(scope: Scope, request: Request<T>, result: Result<T>) {
        if (request.isFinished || scope.isClosed) { request.cancel(); return }
        try {
            delivery.execute { scope.deliver(request) { request.complete(result) } }
        } catch (_: RejectedExecutionException) {
            request.cancel()
        }
    }
}
