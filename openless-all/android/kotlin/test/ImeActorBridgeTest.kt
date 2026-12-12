package com.openless.app

import org.junit.Assert.*
import org.junit.Test
import java.util.Collections
import java.util.concurrent.CompletableFuture
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

class ImeActorBridgeTest {
    private class Fake : ImeActorTransport {
        val calls = Collections.synchronizedList(mutableListOf<String>())
        var gate: CountDownLatch? = null
        val entered = CountDownLatch(1)
        override fun create(configJson: String): String {
            calls.add("create:$configJson")
            entered.countDown()
            gate?.let { check(it.await(5, TimeUnit.SECONDS)) }
            return "18446744073709551615"
        }
        override fun dispatch(handle: String, frame: String): String {
            check(handle == "18446744073709551615")
            calls.add("dispatch:$frame")
            return "{\"ok\":true,\"response\":\"opaque\"}"
        }
        override fun destroy(handle: String): String { calls.add("destroy"); return "{\"ok\":true}" }
    }
    private fun <T> done(f: CompletableFuture<T>): T = f.get(5, TimeUnit.SECONDS)
    private fun fails(f: CompletableFuture<*>) {
        try { done(f); fail("must reject") } catch (_: java.util.concurrent.ExecutionException) { }
    }
    @Test fun disabledDoesNotConstructTransportOrCallJni() {
        val bridge = ImeActorBridge { error("disabled factory must not run") }
        fails(bridge.create("{}")); fails(bridge.dispatchJson("{}")); fails(bridge.destroy())
    }
    @Test fun lifecycleOpaqueJsonOrderingAndDestroyBarrier() {
        val fake = Fake()
        val bridge = ImeActorBridge(true) { fake }
        fails(bridge.dispatchJson("before create"))
        assertEquals("18446744073709551615", done(bridge.create("{\"dataset\":\"1\",\"replica\":\"2\"}")))
        fails(bridge.create("{}"))
        val frame = "{\"version\":1,\"request\":\"1\",\"command\":{\"command\":\"clear_rejections\"}}"
        assertEquals("{\"ok\":true,\"response\":\"opaque\"}", done(bridge.dispatchJson(frame)))
        done(bridge.destroy()); assertSame(bridge.destroy(), bridge.destroy())
        fails(bridge.dispatchJson("late")); fails(bridge.create("{}"))
        assertTrue(fake.calls[0].startsWith("create:"))
        assertEquals("dispatch:$frame", fake.calls[1]); assertEquals("destroy", fake.calls[2])
    }
    @Test fun pendingCreationAndConcurrentDispatchDrainBeforeSingleDestroy() {
        val fake = Fake().apply { gate = CountDownLatch(1) }
        val bridge = ImeActorBridge(true) { fake }
        val created = bridge.create("{}")
        assertTrue(fake.entered.await(5, TimeUnit.SECONDS))
        val a = bridge.dispatchJson("a"); val b = bridge.dispatchJson("b")
        val closed = bridge.destroy(); fails(bridge.dispatchJson("late"))
        assertFalse(closed.isDone)
        fake.gate!!.countDown()
        done(created); done(a); done(b); done(closed)
        assertEquals(listOf("create:{}", "dispatch:a", "dispatch:b", "destroy"), fake.calls)
    }
    @Test fun cancellingCreateFutureStillAllowsTerminalCleanupOfLateHandle() {
        val fake = Fake().apply { gate = CountDownLatch(1) }
        val bridge = ImeActorBridge(true) { fake }
        val created = bridge.create("{}")
        assertTrue(fake.entered.await(5, TimeUnit.SECONDS))
        created.cancel(true)
        val terminal = bridge.destroy()
        fake.gate!!.countDown(); done(terminal)
        assertEquals(listOf("create:{}", "destroy"), fake.calls)
    }
    @Test fun queueBudgetStillReservesDestroyAndSeparateInstancesDoNotBlock() {
        val fake = Fake().apply { gate = CountDownLatch(1) }
        val bridge = ImeActorBridge(true) { fake }
        val created = bridge.create("{}")
        assertTrue(fake.entered.await(5, TimeUnit.SECONDS))
        val pending = (1..31).map { bridge.dispatchJson(it.toString()) }
        fails(bridge.dispatchJson("over budget"))
        val other = ImeActorBridge(true) { Fake() }
        done(other.create("{}")); done(other.destroy())
        val closed = bridge.destroy()
        fake.gate!!.countDown(); done(created); pending.forEach { done(it) }; done(closed)
        assertEquals(1, fake.calls.count { it == "destroy" })
    }
    @Test fun destroyFailureRetainsOwnershipAndAllowsCleanupRetryOnly() {
        var attempts = 0
        val bridge = ImeActorBridge(true) { object : ImeActorTransport {
            override fun create(configJson: String): String = "1"
            override fun dispatch(handle: String, frame: String): String = error("must not dispatch")
            override fun destroy(handle: String): String {
                check(handle == "1")
                if (++attempts == 1) error("native queue unavailable")
                return "{\"ok\":true}"
            }
        } }
        done(bridge.create("{}")); fails(bridge.destroy())
        fails(bridge.dispatchJson("late")); done(bridge.destroy())
        assertEquals(2, attempts)
    }
    @Test fun createFailureDoesNotLeakOrAllowLaterDispatch() {
        val bridge = ImeActorBridge(true) { object : ImeActorTransport {
            override fun create(configJson: String): String = error("synthetic failure")
            override fun dispatch(handle: String, frame: String): String = error("must not run")
            override fun destroy(handle: String): String = error("must not run")
        } }
        fails(bridge.create("{}")); fails(bridge.dispatchJson("{}")); done(bridge.destroy())
    }
}
