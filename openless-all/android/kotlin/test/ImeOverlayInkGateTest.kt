package com.openless.app

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class ImeOverlayInkGateTest {
    private val gate = ImeOverlayInkGate(activationSlop = 8f)

    @Test fun tapOnALetterNeverStartsAStroke() {
        gate.begin(0, 100f, 100f, eligible = true)
        assertFalse(gate.claim(100f, 100f, keyOwnsStream = true))
        assertFalse(gate.claim(103f, 101f, keyOwnsStream = true))
        assertFalse(gate.claiming)
    }

    @Test fun aHeldLetterKeepsItsLongPressPath() {
        gate.begin(0, 100f, 100f, eligible = true)
        // The key already opened its popup: the stream can never become ink.
        assertFalse(gate.claim(100f, 60f, keyOwnsStream = false))
        gate.abandon()
        assertFalse(gate.claim(200f, 100f, keyOwnsStream = true))
        assertFalse(gate.claiming)
    }

    @Test fun aDeliberateDragClaimsTheStreamOnce() {
        gate.begin(3, 100f, 100f, eligible = true)
        assertTrue(gate.claim(100f, 120f, keyOwnsStream = true))
        assertTrue(gate.claiming)
        assertFalse(gate.claim(180f, 120f, keyOwnsStream = true))
    }

    @Test fun theSpaceRowIsNeverInk() {
        gate.begin(0, 100f, 400f, eligible = false)
        assertFalse(gate.claim(240f, 400f, keyOwnsStream = true))
        assertFalse(gate.claiming)
    }

    @Test fun releasedPointerCannotBeReclaimed() {
        gate.begin(1, 10f, 10f, eligible = true)
        gate.end()
        assertFalse(gate.claim(200f, 200f, keyOwnsStream = true))
        assertFalse(gate.armed)
        assertFalse(gate.claiming)
    }
}
