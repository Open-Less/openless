package com.openless.app

import org.junit.Assert.*
import org.junit.Test

class ImeClipboardWorkTest {
    @Test fun cancelSuppressesDeliveryWithoutAdmittingAnOverlappingRequest() {
        val gate = ImeClipboardPolishGate()
        val first = checkNotNull(gate.begin())
        assertNull(gate.begin())
        gate.cancel()
        assertTrue(first.awaitCancellation(0))
        assertNull(gate.begin())
        assertFalse(gate.finish(first))
        val second = checkNotNull(gate.begin())
        assertFalse(gate.finish(first))
        assertTrue(gate.busy)
        assertTrue(gate.finish(second))
        assertFalse(gate.busy)
    }

    @Test fun clipboardExpiryReplacesPendingCallbackAndTeardownRemovesIt() {
        val queued = mutableListOf<Runnable>()
        var expired = 0
        val expiry = ImeClipboardExpiry({ task, delay ->
            assertEquals(120_000L, delay)
            queued.add(task)
        }, { queued.remove(it) }) { expired++ }
        expiry.refresh()
        val identity = queued.single()
        repeat(20) { expiry.refresh() }
        assertSame(identity, queued.single())
        queued.removeAt(0).run()
        assertEquals(1, expired)
        expiry.refresh()
        expiry.clear()
        assertTrue(queued.isEmpty())
        assertEquals(1, expired)
    }
}
