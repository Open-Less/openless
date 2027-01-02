package com.openless.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotSame
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * M-1 regression: undo-delete quick chip lives 15s, then withdraws; a field
 * switch (epoch change) or entering a sensitive field revokes clickability;
 * a stale timer must not withdraw a newer suggestion. Synthetic text only.
 */
class ImeUndoExpiryTest {
    private fun offer(epoch: Long = 7L, expiresAt: Long = 15_000L) =
        ImeUndoOffer(epoch = epoch, expiresAtMs = expiresAt, sensitiveAtOffer = false)

    @Test fun ttlIsFifteenSeconds() {
        assertEquals(15_000L, ImeUndoExpiry.TTL_MS)
    }

    @Test fun ordinarySyntheticTextIsClickableWithinWindow() {
        val o = offer()
        assertTrue(imeUndoOfferClickable(o, 7L, 0L, fieldSensitive = false, inputShown = true, payloadPresent = true))
        assertTrue(imeUndoOfferClickable(o, 7L, 14_999L, fieldSensitive = false, inputShown = true, payloadPresent = true))
    }

    @Test fun chipIsNotClickableAtOrAfterDeadline() {
        val o = offer()
        assertFalse(imeUndoOfferClickable(o, 7L, 15_000L, fieldSensitive = false, inputShown = true, payloadPresent = true))
        assertFalse(imeUndoOfferClickable(o, 7L, 60_000L, fieldSensitive = false, inputShown = true, payloadPresent = true))
    }

    @Test fun fieldChangeRevokesClickability() {
        val o = offer(epoch = 7L)
        // Focus moved to another field -> new epoch; old offer must not restore.
        assertFalse(imeUndoOfferClickable(o, 8L, 1_000L, fieldSensitive = false, inputShown = true, payloadPresent = true))
    }

    @Test fun sensitiveFieldRevokesClickability() {
        val o = offer()
        assertFalse(imeUndoOfferClickable(o, 7L, 1_000L, fieldSensitive = true, inputShown = true, payloadPresent = true))
        // Offer created while sensitive (defensive) is never clickable.
        val sensitiveAtOffer = ImeUndoOffer(7L, 15_000L, sensitiveAtOffer = true)
        assertFalse(
            imeUndoOfferClickable(sensitiveAtOffer, 7L, 1_000L, fieldSensitive = false, inputShown = true, payloadPresent = true)
        )
    }

    @Test fun hiddenInputOrMissingPayloadRevokesClickability() {
        val o = offer()
        assertFalse(imeUndoOfferClickable(o, 7L, 1_000L, fieldSensitive = false, inputShown = false, payloadPresent = true))
        assertFalse(imeUndoOfferClickable(o, 7L, 1_000L, fieldSensitive = false, inputShown = true, payloadPresent = false))
        assertFalse(imeUndoOfferClickable(null, 7L, 1_000L, fieldSensitive = false, inputShown = true, payloadPresent = true))
    }

    @Test fun expiryTimerFiresOnceAtDeadlineAndCancelPreventsIt() {
        val queued = mutableListOf<Pair<Runnable, Long>>()
        var expired = 0
        val expiry = ImeUndoExpiry(
            postDelayed = { task, delay -> queued.add(task to delay) },
            remove = { task -> queued.removeAll { it.first === task } },
        ) { expired++ }

        expiry.schedule()
        assertEquals(1, queued.size)
        assertEquals(ImeUndoExpiry.TTL_MS, queued.single().second)
        queued.single().first.run()
        assertEquals(1, expired)

        // Cancelled (e.g. field switch revoked the chip): timer never fires.
        expiry.schedule()
        expiry.cancel()
        assertTrue(queued.isEmpty())
        assertEquals(1, expired)

        // Rescheduling replaces the pending callback, like a newer offer.
        expiry.schedule()
        val first = queued.single().first
        expiry.schedule()
        assertEquals(1, queued.size)
        assertTrue(queued.single().first === first)
    }

    @Test fun staleTimerDoesNotDismissNewerOffer() {
        // Mirrors the service guard: the expiry callback only dismisses when
        // the current offer is the same instance (reference identity) and
        // the deadline passed. Value equality alone is not enough: a
        // same-millisecond replacement compares equal but must survive.
        var dismissed = false
        val current = ImeUndoOffer(epoch = 8L, expiresAtMs = 30_000L, sensitiveAtOffer = false)
        val stale = ImeUndoOffer(epoch = 7L, expiresAtMs = 15_000L, sensitiveAtOffer = false)
        val sameValueStale = ImeUndoOffer(epoch = 8L, expiresAtMs = 30_000L, sensitiveAtOffer = false)
        fun onExpiry(firedFor: ImeUndoOffer, now: Long) {
            if (imeUndoOfferIsCurrent(current, firedFor) && imeUndoExpiryDue(current, true, now)) dismissed = true
        }
        onExpiry(stale, 15_000L) // old 15s timer fires after a newer suggestion appeared
        assertFalse(dismissed)
        onExpiry(sameValueStale, 30_000L) // value-equal but different instance: no-op
        assertFalse(dismissed)
        onExpiry(current, 29_999L)
        assertFalse(dismissed)
        onExpiry(current, 30_000L)
        assertTrue(dismissed)
    }

    /**
     * Minimal harness mirroring the service's click/dismiss/expiry guards:
     * a callback captured for [captured] acts only while it is still the
     * current instance; otherwise it neither commits nor clears.
     */
    private class UndoHarness(var current: ImeUndoOffer?, var payload: String?) {
        val committed = mutableListOf<String>()
        fun click(captured: ImeUndoOffer?, capturedPayload: String, nowMs: Long, sensitive: Boolean = false): Boolean {
            val clickable = imeUndoOfferIsCurrent(current, captured) &&
                imeUndoOfferClickable(captured, captured!!.epoch, nowMs, sensitive, inputShown = true, payloadPresent = payload != null)
            if (!clickable) {
                if (imeUndoOfferIsCurrent(current, captured)) { current = null; payload = null }
                return false
            }
            committed += capturedPayload
            current = null; payload = null
            return true
        }
        fun dismiss(captured: ImeUndoOffer?): Boolean {
            if (!imeUndoOfferIsCurrent(current, captured)) return false
            current = null; payload = null
            return true
        }
        fun expire(captured: ImeUndoOffer?, nowMs: Long): Boolean {
            if (!imeUndoOfferIsCurrent(current, captured)) return false
            if (!imeUndoExpiryDue(current, true, nowMs)) return false
            current = null; payload = null
            return true
        }
    }

    @Test fun sameMillisecondOldClickCannotCommitOldTextOrClearNewOffer() {
        // Two offers created in the same millisecond: equal by value,
        // different instances. The old click must not commit the old text
        // (payload is the new one) and must not clear the new offer.
        val oldOffer = ImeUndoOffer(epoch = 7L, expiresAtMs = 15_000L, sensitiveAtOffer = false)
        val newOffer = ImeUndoOffer(epoch = 7L, expiresAtMs = 15_000L, sensitiveAtOffer = false)
        assertEquals(oldOffer, newOffer)
        assertNotSame(oldOffer, newOffer)
        val harness = UndoHarness(current = newOffer, payload = "new synthetic text")

        assertFalse(harness.click(oldOffer, "old synthetic text", nowMs = 1_000L))
        assertTrue(harness.committed.isEmpty())
        assertSame(newOffer, harness.current)
        assertEquals("new synthetic text", harness.payload)
    }

    @Test fun sameMillisecondStaleDismissAndExpiryCannotClearNewOffer() {
        val oldOffer = ImeUndoOffer(epoch = 7L, expiresAtMs = 15_000L, sensitiveAtOffer = false)
        val newOffer = ImeUndoOffer(epoch = 7L, expiresAtMs = 15_000L, sensitiveAtOffer = false)
        val harness = UndoHarness(current = newOffer, payload = "new synthetic text")

        // Old close callback: no-op, new offer intact.
        assertFalse(harness.dismiss(oldOffer))
        assertSame(newOffer, harness.current)
        assertEquals("new synthetic text", harness.payload)
        // Old expiry timer at the shared deadline: still a no-op for the new offer.
        assertFalse(harness.expire(oldOffer, nowMs = 15_000L))
        assertSame(newOffer, harness.current)
        assertEquals("new synthetic text", harness.payload)
    }

    @Test fun sameMillisecondNewOfferClickCommitsNewText() {
        val newOffer = ImeUndoOffer(epoch = 7L, expiresAtMs = 15_000L, sensitiveAtOffer = false)
        val harness = UndoHarness(current = newOffer, payload = "new synthetic text")
        assertTrue(harness.click(newOffer, "new synthetic text", nowMs = 14_999L))
        assertEquals(listOf("new synthetic text"), harness.committed)
        assertNull(harness.current)
        assertNull(harness.payload)
    }

    @Test fun expiredOfferClickNeverCommitsAndExpiryClearsIt() {
        val offer = ImeUndoOffer(epoch = 7L, expiresAtMs = 15_000L, sensitiveAtOffer = false)
        val harness = UndoHarness(current = offer, payload = "synthetic text")
        // Before the deadline the expiry does not clear; at/past it, it does.
        assertFalse(harness.expire(offer, nowMs = 14_999L))
        assertSame(offer, harness.current)
        assertTrue(harness.expire(offer, nowMs = 15_000L))
        assertNull(harness.current)
        assertNull(harness.payload)

        // A click after the deadline never commits and clears the stale offer.
        val harness2 = UndoHarness(current = offer, payload = "synthetic text")
        assertFalse(harness2.click(offer, "synthetic text", nowMs = 15_000L))
        assertTrue(harness2.committed.isEmpty())
        assertNull(harness2.current)
        assertNull(harness2.payload)
    }

    @Test fun sensitiveFieldClickNeverCommitsAndClearsOffer() {
        // Entering a sensitive field revokes the offer: the click commits
        // nothing and the current offer is cleared (no lingering prompt).
        val offer = ImeUndoOffer(epoch = 7L, expiresAtMs = 15_000L, sensitiveAtOffer = false)
        val harness = UndoHarness(current = offer, payload = "synthetic text")
        assertFalse(harness.click(offer, "synthetic text", nowMs = 1_000L, sensitive = true))
        assertTrue(harness.committed.isEmpty())
        assertNull(harness.current)
        assertNull(harness.payload)
    }
}
