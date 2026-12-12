package com.openless.app

import org.junit.Assert.*
import org.junit.Test

class RimeDeliveryTest {
    @Test fun ackLossNeverReplaysEvenAcrossRecreation() {
        for (next in listOf("old", "new")) {
            val d = RimeDelivery()
            var writes = 0
            var acks = 0
            d.stage("x", "old")
            assertTrue(runCatching { d.drain("old", { writes++; true }) { error("lost") } }.isFailure)
            d.drain(next, { writes++; true }) { acks++ }
            assertEquals(1, writes)
            assertEquals(if (next == "old") 1 else 0, acks)
            assertEquals(RimeDelivery.Phase.Acked, d.phase)
        }
    }
    @Test fun unknownQuarantinedUntilEditorChange() {
        val d = RimeDelivery()
        d.stage("x")
        runCatching { d.drain("", { error("unknown") }) {} }
        var writes = 0
        runCatching { d.drain("", { writes++; true }) {} }
        assertEquals("x", d.draft)
        d.reset()
        d.drain("new", { writes++; true }) {}
        assertEquals(0, writes)
    }
    @Test fun sameTextDifferentConsumptionIsNotInterchangeable() {
        val t = RimeCandidateToken("s",1,2,0,"中","phrase",0,1)
        assertNotEquals(t, t.copy(index=1,end=2))
        assertNotEquals(t, t.copy(revision=3))
    }
}
