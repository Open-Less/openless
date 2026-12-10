package com.openless.app.mainui.core

import java.util.ArrayDeque
import java.util.concurrent.Executor
import java.util.concurrent.RejectedExecutionException
import org.junit.Assert.*
import org.junit.Test

class NativeCommandQueueTest {
    private class Steps : Executor {
        private val tasks = ArrayDeque<Runnable>()
        override fun execute(command: Runnable) { tasks.addLast(command) }
        fun next() { tasks.removeFirst().run() }
        fun drain() { while (tasks.isNotEmpty()) next() }
    }

    @Test fun nativeWorkAndDeliveryUseSeparateExecutors() {
        val worker = Steps(); val ui = Steps()
        val invoked = mutableListOf<String>(); val delivered = mutableListOf<String>()
        val queue = NativeCommandQueue(worker, ui) { command, args ->
            invoked.add(command + args); "result"
        }
        val call = queue.submit(queue.openScope(), "read", "{}") { delivered.add(it.getOrThrow()) }
        assertTrue(invoked.isEmpty()); assertTrue(delivered.isEmpty())
        worker.next()
        assertEquals(listOf("read{}"), invoked); assertTrue(delivered.isEmpty())
        assertTrue(call.wasDispatched); assertFalse(call.isFinished)
        ui.next()
        assertEquals(listOf("result"), delivered); assertTrue(call.isFinished)
    }

    @Test fun cancellationBeforeDispatchSkipsNativeAndCallback() {
        val worker = Steps(); val ui = Steps(); var effects = 0; var callbacks = 0
        val queue = NativeCommandQueue(worker, ui) { _, _ -> effects++; "ok" }
        val call = queue.submit(queue.openScope(), "save", "{}") { callbacks++ }
        call.cancel(); worker.drain(); ui.drain()
        assertEquals(0, effects); assertEquals(0, callbacks)
        assertFalse(call.wasDispatched); assertTrue(call.isFinished)
    }

    @Test fun cancellationAfterNativeCompletionSkipsQueuedUiButDoesNotUndoEffects() {
        val worker = Steps(); val ui = Steps(); var effects = 0; var callbacks = 0
        val queue = NativeCommandQueue(worker, ui) { _, _ -> effects++; "ok" }
        val call = queue.submit(queue.openScope(), "save", "{}") { callbacks++ }
        worker.next(); call.cancel(); ui.drain()
        assertEquals(1, effects); assertEquals(0, callbacks)
        assertTrue(call.wasDispatched)
    }

    @Test fun closingOneScopeDoesNotCancelAnotherOrGlobalBackend() {
        val worker = Steps(); val ui = Steps(); var effects = 0
        val delivered = mutableListOf<String>()
        val queue = NativeCommandQueue(worker, ui) { command, _ -> effects++; command }
        val first = queue.openScope(); val second = queue.openScope()
        queue.submit(first, "old", "{}") { delivered.add(it.getOrThrow()) }
        queue.submit(second, "new", "{}") { delivered.add(it.getOrThrow()) }
        first.close(); first.close(); worker.drain(); ui.drain()
        assertEquals(1, effects); assertEquals(listOf("new"), delivered)
        assertTrue(first.isClosed); assertFalse(second.isClosed)
    }

    @Test fun closingAfterNativeBeforeUiNeverUpdatesDestroyedScreen() {
        val worker = Steps(); val ui = Steps(); var callbacks = 0
        val queue = NativeCommandQueue(worker, ui) { _, _ -> "ok" }
        val scope = queue.openScope()
        val call = queue.submit(scope, "read", "{}") { callbacks++ }
        worker.next(); scope.close(); ui.drain()
        assertEquals(0, callbacks); assertTrue(call.isFinished)
    }

    @Test fun submitToClosedScopeDoesNotInvoke() {
        val worker = Steps(); val ui = Steps(); var effects = 0
        val queue = NativeCommandQueue(worker, ui) { _, _ -> effects++; "ok" }
        val scope = queue.openScope(); scope.close()
        val call = queue.submit(scope, "read", "{}") { fail("closed scope delivered") }
        worker.drain(); ui.drain()
        assertEquals(0, effects); assertFalse(call.wasDispatched); assertTrue(call.isFinished)
    }

    @Test fun nativeExceptionIsDeliveredOnceWithoutAutomaticRetry() {
        val worker = Steps(); val ui = Steps(); var attempts = 0; var callbacks = 0
        val queue = NativeCommandQueue(worker, ui) { _, _ -> attempts++; error("fixture error") }
        queue.submit(queue.openScope(), "write", "{}") {
            callbacks++; assertTrue(it.isFailure); assertEquals("fixture error", it.exceptionOrNull()?.message)
        }
        worker.drain(); ui.drain()
        assertEquals(1, attempts); assertEquals(1, callbacks)
    }

    @Test fun rejectedWorkerIsReportedOnDeliveryExecutorWithoutNativeEffect() {
        val ui = Steps(); var effects = 0; var callbacks = 0
        val reject = Executor { throw RejectedExecutionException("fixture reject") }
        val queue = NativeCommandQueue(reject, ui) { _, _ -> effects++; "ok" }
        val call = queue.submit(queue.openScope(), "read", "{}") {
            callbacks++; assertTrue(it.exceptionOrNull() is RejectedExecutionException)
        }
        assertEquals(0, callbacks); ui.drain()
        assertEquals(0, effects); assertEquals(1, callbacks); assertTrue(call.isFinished)
    }

    @Test fun rejectedUiDiscardsResultWithoutRetryOrLeakingActiveCall() {
        val worker = Steps(); var effects = 0; var callbacks = 0
        val reject = Executor { throw RejectedExecutionException("fixture reject") }
        val queue = NativeCommandQueue(worker, reject) { _, _ -> effects++; "ok" }
        val call = queue.submit(queue.openScope(), "save", "{}") { callbacks++ }
        worker.drain()
        assertEquals(1, effects); assertEquals(0, callbacks); assertTrue(call.isFinished)
    }

    @Test fun rejectedUiNotifiesTerminalListenerAfterNativeDispatchWithoutCallback() {
        val worker = Steps(); var effects = 0; var callbacks = 0; var terminal: NativeCommandQueue.Call? = null
        val reject = Executor { throw RejectedExecutionException("fixture reject") }
        val queue = NativeCommandQueue(worker, reject) { _, _ -> effects++; "ok" }
        val call = queue.submit(queue.openScope(), "save", "{}") { callbacks++ }
        call.addTerminalListener { terminal = it }
        worker.drain()
        assertEquals(1, effects); assertEquals(0, callbacks); assertTrue(call.isFinished)
        assertTrue(call.wasDispatched); assertSame(call, terminal)
    }

    @Test fun terminalListenerRegisteredAfterCancellationIsNotLostOrRepeated() {
        val worker = Steps(); val ui = Steps()
        val queue = NativeCommandQueue(worker, ui) { _, _ -> "ok" }
        val call = queue.submit(queue.openScope(), "save", "{}") { fail("canceled callback") }
        call.cancel()
        var notifications = 0
        call.addTerminalListener { notifications++ }
        call.addTerminalListener { notifications++ }
        assertEquals(2, notifications)
        call.cancel()
        assertEquals(2, notifications)
    }

    @Test fun aScopeCannotBeAccidentallyUsedByAnotherTransport() {
        val worker = Steps(); val ui = Steps()
        val first = NativeCommandQueue(worker, ui) { _, _ -> "first" }
        val second = NativeCommandQueue(worker, ui) { _, _ -> "second" }
        try {
            second.submit(first.openScope(), "read", "{}") { fail("wrong dispatcher") }
            fail("Expected scope mismatch")
        } catch (_: IllegalArgumentException) { }
    }

    @Test fun callbackMayCloseItsOwnScopeWithoutDeadlockOrRepeatedDelivery() {
        val worker = Steps(); val ui = Steps(); var callbacks = 0
        val queue = NativeCommandQueue(worker, ui) { _, _ -> "ok" }
        val scope = queue.openScope()
        queue.submit(scope, "read", "{}") { callbacks++; scope.close() }
        worker.drain(); ui.drain()
        assertEquals(1, callbacks); assertTrue(scope.isClosed)
    }

    @Test fun decodingRunsOnWorkerBeforeUiDelivery() {
        val worker = Steps(); val ui = Steps(); val order = mutableListOf<String>(); var value = -1
        val queue = NativeCommandQueue(worker, ui) { _, _ -> order.add("native"); "payload" }
        queue.submitDecoded(queue.openScope(), "read", "{}", { raw -> order.add("decode"); raw.length }) {
            order.add("ui"); value = it.getOrThrow()
        }
        assertTrue(order.isEmpty()); worker.next()
        assertEquals(listOf("native", "decode"), order); assertEquals(-1, value)
        ui.next(); assertEquals(listOf("native", "decode", "ui"), order); assertEquals(7, value)
    }

    @Test fun decoderFailureDoesNotReplayNativeSideEffect() {
        val worker = Steps(); val ui = Steps(); var effects = 0; var callbacks = 0
        val queue = NativeCommandQueue(worker, ui) { _, _ -> effects++; "malformed" }
        queue.submitDecoded<String>(queue.openScope(), "read", "{}", { error("fixture decode") }) {
            callbacks++; assertTrue(it.isFailure)
        }
        worker.drain(); ui.drain(); assertEquals(1, effects); assertEquals(1, callbacks)
    }

    @Test fun missingNativeBindingIsReportedWithoutRetry() {
        val worker = Steps(); val ui = Steps(); var attempts = 0; var callbacks = 0
        val queue = NativeCommandQueue(worker, ui) { _, _ -> attempts++; throw UnsatisfiedLinkError("fixture missing binding") }
        queue.submit(queue.openScope(), "bootstrap", "{}") {
            callbacks++; assertTrue(it.exceptionOrNull() is UnsatisfiedLinkError)
        }
        worker.drain(); ui.drain()
        assertEquals(1, attempts); assertEquals(1, callbacks)
    }

    @Test fun requestHandleDoesNotExposeCredentialPayloadViaToString() {
        val worker = Steps(); val ui = Steps()
        val queue = NativeCommandQueue(worker, ui) { _, _ -> "ok" }
        val call = queue.submit(queue.openScope(), "credential", "secret-fixture") { }
        assertFalse(call.toString().contains("secret-fixture"))
        call.cancel(); worker.drain(); ui.drain()
    }
}
