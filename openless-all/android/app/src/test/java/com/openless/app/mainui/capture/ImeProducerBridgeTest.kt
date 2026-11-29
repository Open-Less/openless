package com.openless.app.mainui.capture

import com.openless.app.CaptureProducerOwner
import com.openless.app.CaptureProducerSource
import com.openless.app.ImeProducerCaptureBinding
import com.openless.app.OpenLessProducerCaptureBridge
import org.junit.Assert.*
import org.junit.Test

/** Pure adapter tests: no Application/JNI, recording, permission or target writes. */
class ImeProducerBridgeTest {
    private class Bridge : OpenLessProducerCaptureBridge {
        data class Evidence(val owner: CaptureProducerOwner, val active: Boolean,
            val attached: Boolean, val sensitive: Boolean)
        val evidence = mutableListOf<Evidence>()
        val commands = mutableListOf<Pair<CaptureProducerOwner, String>>()
        val revoked = mutableListOf<CaptureProducerOwner>()
        override fun updateOwner(owner: CaptureProducerOwner, active: Boolean,
            attached: Boolean, sensitive: Boolean) {
            evidence += Evidence(owner, active, attached, sensitive)
        }
        override fun command(owner: CaptureProducerOwner, json: String): String {
            commands += owner to json
            return "{\"ok\":true,\"queued\":true}"
        }
        override fun revokeOwner(owner: CaptureProducerOwner) { revoked += owner }
    }

    @Test fun legacyApplicationPreservesEveryCommandByteAndResponse() {
        val binding = ImeProducerCaptureBinding(null)
        val calls = mutableListOf<String>()
        val payloads = listOf(
            "{\"action\":\"start\",\"requestId\":17,\"raw\":true,\"cursorBefore\":\"a\\nb\"}",
            "{\"action\":\"stop\",\"sessionId\":\"opaque-core-id\",\"quickNote\":true}",
            "{\"action\":\"cancel\",\"cloud\":true}",
        )
        payloads.forEach { payload ->
            val response = binding.command("legacy-action", payload) {
                calls += it
                "legacy:$it"
            }
            assertEquals("legacy:$payload", response)
        }
        assertEquals(payloads, calls)
        binding.bindTarget(false, false, true)
        binding.revoke()
        assertEquals("unchanged", binding.command("start", "bytes") { "unchanged" })
    }

    @Test fun activeTargetUsesBridgeWithoutLegacyFallbackOrPayloadRewriting() {
        val bridge = Bridge()
        val binding = ImeProducerCaptureBinding(bridge)
        binding.bindTarget(true, true, false)
        assertFalse(binding.canCapture()) // target alone is not a visible producer
        binding.update(true, true, true, false)
        val raw = " {\"action\":\"start\",\"requestId\":42,\"raw\":true,\"quickNote\":false,\"cloud\":false} "
        assertEquals("{\"ok\":true,\"queued\":true}", binding.command("start", raw) { error("No JNI fallback") })
        assertEquals(raw, bridge.commands.single().second)
        assertEquals(CaptureProducerSource.IME, bridge.commands.single().first.source)
        assertTrue(bridge.commands.single().first.valid())
        // Admission alone does not mutate owner evidence into a started microphone session.
        assertEquals(bridge.evidence.last().owner, bridge.commands.single().first)
    }

    @Test fun unknownProtectedDetachedAndHiddenTargetsCannotCapture() {
        val bridge = Bridge()
        val binding = ImeProducerCaptureBinding(bridge)
        for (flags in listOf(
            listOf(true, false, true, false), // unknown editor
            listOf(true, true, true, true), // sensitive editor
            listOf(true, true, false, false), // no input connection
            listOf(false, true, true, false), // view not active
        )) {
            binding.update(flags[0], flags[1], flags[2], flags[3])
            assertFalse(binding.canCapture())
            assertTrue(binding.command("start", "rejected") { error("No fallback") }.contains("\"ok\":false"))
        }
        assertTrue(bridge.commands.isEmpty())
        // A scoped cancel remains possible before owner revocation even if the target was lost.
        binding.command("cancel", "cancel-exact-owner") { error("No fallback") }
        assertEquals("cancel-exact-owner", bridge.commands.single().second)
    }

    @Test fun hideAndTargetReplacementRevokeOnlyExactOwnerAndNeverReuseToken() {
        val bridge = Bridge()
        val binding = ImeProducerCaptureBinding(bridge)
        binding.bindTarget(true, true, false)
        binding.update(true, true, true, false)
        val first = bridge.evidence.last().owner
        binding.command("cancel", "cancel-before-revoke") { error("No fallback") }
        binding.revoke()
        binding.revoke() // idempotent lifecycle cleanup
        assertEquals(listOf(first), bridge.revoked)
        assertEquals(first, bridge.commands.single().first)
        assertFalse(binding.canCapture())
        assertTrue(binding.command("start", "stale") { error("No fallback") }.contains("\"ok\":false"))
        binding.update(true, true, true, false) // same InputConnection shown again gets a fresh owner
        val second = bridge.evidence.last().owner
        assertEquals(first.generation, second.generation)
        assertTrue(second.targetEpoch > first.targetEpoch)
        binding.bindTarget(true, true, false) // onStartInput creates a new target
        val third = bridge.evidence.last().owner
        assertTrue(third.targetEpoch > second.targetEpoch)
        assertEquals(listOf(first, second), bridge.revoked)
    }

    @Test fun failedHostRegistrationFailsClosedWithoutLegacyFallback() {
        val revoked = mutableListOf<CaptureProducerOwner>()
        val bridge = object : OpenLessProducerCaptureBridge {
            override fun updateOwner(owner: CaptureProducerOwner, active: Boolean,
                attached: Boolean, sensitive: Boolean) { error("fixture registration failed") }
            override fun command(owner: CaptureProducerOwner, json: String): String = error("Must not dispatch")
            override fun revokeOwner(owner: CaptureProducerOwner) {
                revoked += owner
                error("fixture revocation unavailable")
            }
        }
        val binding = ImeProducerCaptureBinding(bridge)
        binding.bindTarget(true, true, false)
        assertFalse(binding.canCapture())
        assertEquals(1, revoked.size)
        assertTrue(binding.command("start", "payload") { error("No legacy fallback") }.contains("\"ok\":false"))
        binding.revoke()
        assertEquals(1, revoked.size)
    }

    @Test fun serviceGenerationsArePositiveAndProcessUnique() {
        val first = ImeProducerCaptureBinding(Bridge())
        val second = ImeProducerCaptureBinding(Bridge())
        assertTrue(first.generation > 0)
        assertTrue(second.generation > first.generation)
    }
}
