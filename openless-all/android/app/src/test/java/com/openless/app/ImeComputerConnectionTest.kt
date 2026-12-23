package com.openless.app

import com.openless.app.ImeComputerConnection.Result
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test
import kotlinx.coroutines.runBlocking
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

class ImeComputerConnectionTest {
    private val client = ImeComputerConnection
    private class Fake(override val address: String, val result: Result = Result.OK) : ImeComputerConnection.Peer {
        var onRequest: (JSONObject) -> Unit = { error("unexpected request") }
        override val clipboard = ImeComputerConnection.ClipboardChannel { onRequest(it) }
        val writes = mutableListOf<String>()
        val started = CountDownLatch(1)
        val release = CountDownLatch(1)
        var closed = false
        override fun close() { closed = true }
        override fun commit(text: String, stillSelected: () -> Boolean): Result {
            check(stillSelected())
            writes.add(text)
            started.countDown()
            check(release.await(5, TimeUnit.SECONDS))
            return result
        }
    }

    @Test fun manualClipboardRequiresLivePermissionAndChecksBothDirections() = runBlocking {
        val router = ImeComputerConnection.Router()
        val peer = Fake("mock")
        router.attach(peer)
        val target = requireNotNull(router.target.value)
        val channel = peer.clipboard
        val allow = JSONObject().put("type", "clipboard_permission").put("enabled", true)
        channel.receive(allow)
        assertNull(channel.permission.value)
        channel.negotiate(JSONObject().put("type", "auth").put("ok", true).put("commit_text", true).put("clipboard_text_v1", true))
        assertNull(channel.permission.value)
        channel.receive(allow)
        assertNull(channel.permission.value)
        channel.receive(allow.put("grant", "test-only"))
        val grant = requireNotNull(channel.permission.value)
        assertFalse(grant.toString().contains("test-only"))
        var reads = 0
        val writes = mutableListOf<String>()
        var foreground = false
        var sent = "hello world"
        var received = "来自电脑"
        val messages = mutableListOf<JSONObject>()
        var duringRequest: () -> Unit = {}
        peer.onRequest = { request ->
            messages.add(request)
            duringRequest()
            val response = JSONObject().put("type", "clipboard_ack").put("ok", true)
            channel.receive(response.put("id", "stale").put("text", "wrong"))
            channel.receive(JSONObject(response.toString()).put("id", request.getString("id")).put("text", received))
        }
        suspend fun transfer(push: Boolean) = client.transferClipboard(target, grant, push, { foreground },
            { reads++; sent }, { writes.add(it) }, router)
        assertEquals(Result.REJECTED, transfer(true))
        assertEquals(0, reads)
        foreground = true
        assertEquals(Result.OK, transfer(true))
        assertEquals("clipboard_push", messages.single().getString("type"))
        assertEquals(false, messages.single().get("sensitive"))
        assertEquals(sent, messages.single().getString("text"))
        assertEquals(Result.OK, transfer(false))
        assertEquals(1, reads)
        assertEquals("clipboard_pull", messages.last().getString("type"))
        assertFalse(messages.last().has("text"))
        assertEquals(listOf("1", "2"), messages.map { it.getString("id") })
        assertTrue(messages.all { it.getString("grant") == "test-only" })
        sent = "验证码：123456"
        assertEquals(Result.INVALID_INPUT, transfer(true))
        assertEquals(2, messages.size)
        received = "password: hello"
        assertEquals(Result.INVALID_INPUT, transfer(false))
        received = "should not copy"
        duringRequest = { foreground = false }
        assertEquals(Result.UNKNOWN, transfer(false))
        foreground = true
        duringRequest = { channel.receive(allow.put("grant", "new-test-only")) }
        assertEquals(Result.UNKNOWN, transfer(false))
        assertEquals(Result.REJECTED, transfer(true))
        assertEquals(2, reads)
        assertEquals(listOf("来自电脑"), writes)
        router.remove(peer)
    }

    @Test fun clipboardRejectsSensitivePlainTextAndPreservesSafeMultiline() {
        listOf("", " ", "1234", "１２-３４", "1 2 3 4", "paSSword: test", "API_KEY: xx", "验证码 12", "aB123!",
            "a\u0000", "a\u200b", "\uD800", "😀".repeat(1025)).forEach { assertFalse(client.safeClipboard(it)) }
        assertTrue(client.safeClipboard("你好\nhello\tworld"))
        assertTrue(client.safeClipboard("😀".repeat(1024)))
    }

    @Test fun settingsToKeyboardUsesTheSameSelectionAndOrderedQueue() {
        val router = ImeComputerConnection.Router()
        val a = Fake("A")
        val b = Fake("B")
        router.attach(a)
        router.attach(b)
        assertTrue(router.select(router.targets.value.first()))
        val keyboard = router.target.value
        assertSame(router.targets.value.first(), keyboard)
        val replies = CountDownLatch(3)
        for (text in listOf("甲", "乙", "丙")) {
            assertTrue(router.enqueue(text, keyboard) { if (it == Result.OK) replies.countDown() })
        }
        assertTrue(a.started.await(5, TimeUnit.SECONDS))
        assertEquals(listOf("甲"), a.writes)
        a.release.countDown()
        assertTrue(replies.await(5, TimeUnit.SECONDS))
        assertEquals(listOf("甲", "乙", "丙"), a.writes)
        assertTrue(b.writes.isEmpty())
        router.disconnect(requireNotNull(keyboard))
        assertNull(router.target.value)
        assertFalse(b.closed)
        router.remove(b)
    }

    @Test fun switchingBackDoesNotReviveQueuedCommitsOrBlockTheNewComputer() {
        val router = ImeComputerConnection.Router()
        val a = Fake("A")
        val b = Fake("B")
        router.attach(a)
        val original = router.target.value
        val cancelled = CountDownLatch(1)
        assertTrue(router.enqueue("first", original) {})
        assertTrue(a.started.await(5, TimeUnit.SECONDS))
        assertTrue(router.enqueue("stale", original) { if (it == Result.CONNECTION_FAILED) cancelled.countDown() })
        router.attach(b)
        val sent = CountDownLatch(1)
        b.release.countDown()
        assertTrue(router.enqueue("second", router.target.value) { if (it == Result.OK) sent.countDown() })
        assertTrue(sent.await(5, TimeUnit.SECONDS))
        assertTrue(router.select(router.targets.value.first()))
        assertFalse(router.enqueue("late", original) {})
        a.release.countDown()
        assertTrue(cancelled.await(5, TimeUnit.SECONDS))
        assertEquals(listOf("first"), a.writes)
        assertEquals(listOf("second"), b.writes)
        router.remove(a)
        router.remove(b)
    }

    @Test fun unknownDoesNotRetryOrDisconnectAnotherComputer() {
        val router = ImeComputerConnection.Router()
        val a = Fake("A", Result.UNKNOWN)
        val b = Fake("B")
        router.attach(a)
        val done = CountDownLatch(1)
        assertTrue(router.enqueue("once", router.target.value) { if (it == Result.UNKNOWN) done.countDown() })
        assertTrue(a.started.await(5, TimeUnit.SECONDS))
        router.attach(b)
        a.release.countDown()
        assertTrue(done.await(5, TimeUnit.SECONDS))
        assertTrue(a.closed)
        assertEquals(listOf("once"), a.writes)
        assertEquals("B", router.target.value?.address)
        val replacement = Fake("B")
        val stale = requireNotNull(router.target.value)
        router.attach(replacement)
        router.disconnect(stale)
        assertTrue(b.closed)
        assertFalse(replacement.closed)
        assertFalse(router.enqueue("wrong", stale) {})
        router.remove(replacement)
    }
    private val fp = "ab".repeat(32)
    private val uri = "openless-remote://192.168.1.2:8443?pin=042069&ips=192.168.1.2,fd00::9&mdns=_openless._tcp.local.&fp=$fp"

    @Test fun desktopPayloadPreservesLeadingZeroAndDeduplicatesIpAlternatives() {
        val pair = requireNotNull(client.parse(uri))
        assertEquals(listOf("192.168.1.2", "fd00::9"), pair.hosts)
        assertEquals("042069", pair.pin)
        assertEquals(8443, pair.port)
        assertFalse(pair.toString().contains(pair.pin))
        assertEquals("fd00::9", client.parse("openless-remote://[fd00::9]:9443?pin=042069&fp=$fp")?.hosts?.first())
        val manual = requireNotNull(client.manual("https://192.168.1.2:8443/", pair.pin, "AB ".repeat(32)))
        assertEquals(fp, manual.fingerprint)
        assertEquals(pair.hosts.first(), manual.hosts.single())
    }

    @Test fun multiInterfaceDesktopKeepsPrimaryAndLaterAddresses() {
        val ips = (1..6).map { "10.0.0.$it" }
        val raw = "openless-remote://[fd00::9]:9443?pin=042069&fp=$fp&ips="
        val pair = requireNotNull(client.parse(raw + "fd00::8," + ips.joinToString(",") + ",fd00::9,10.0.0.1"))
        assertEquals(listOf("fd00::9") + ips + "fd00::8", pair.hosts)
        assertEquals(9443, pair.port)
        assertEquals(16, requireNotNull(client.parse(raw + (1..40).joinToString(",") { "10.0.0.$it" })).hosts.size)
    }

    @Test fun rejectUnpinnedAmbiguousOrMalformedPayloads() {
        listOf(uri.substringBefore("&fp="), uri + "&pin=654321", uri + "&fp=$fp", uri + "#secret",
            uri.replace(fp, "zz".repeat(32)), uri.replace("042069", "42069"), uri.replace("8443", "65536"),
            uri.replace("openless-remote", "http"), uri.replace("192.168.1.2", "user@192.168.1.2"),
            uri.replace("192.168.1.2", "example.org")).forEach { assertNull(client.parse(it)) }
        assertNull(client.manual("http://192.168.1.2", "042069", fp))
        assertNull(client.manual("192.168.1.2?pin=042069", "042069", fp))
    }

    @Test fun authenticationAndExplicitTextCapabilityAreBothRequired() {
        val reply = JSONObject().put("type", "auth").put("ok", false)
        assertEquals(Result.AUTH_FAILED, client.auth(reply))
        assertEquals(Result.UNSUPPORTED, client.auth(reply.put("ok", true)))
        assertEquals(Result.UNSUPPORTED, client.auth(reply.put("commit_text", "true")))
        assertEquals(Result.OK, client.auth(reply.put("commit_text", true)))
    }

    @Test fun noSuccessWithoutMatchingPositiveAck() {
        val ack = JSONObject().put("type", "commit_text_ack").put("id", "a").put("ok", true)
        assertEquals(Result.UNKNOWN, client.ack(null, "a"))
        assertEquals(Result.UNKNOWN, client.ack(ack, "b"))
        assertEquals(Result.OK, client.ack(ack, "a"))
        assertEquals(Result.REJECTED, client.ack(ack.put("ok", false), "a"))
        assertEquals(Result.UNKNOWN, client.ack(ack.put("reason", "outcome-unknown"), "a"))
        assertEquals(Result.UNKNOWN, client.ack(ack.put("reason", "duplicate"), "a"))
        assertEquals(Result.UNKNOWN, client.ack(ack.put("ok", "true"), "a"))
        assertEquals(Result.UNKNOWN, client.ack(ack.put("ok", true).put("type", "auth"), "a"))
    }

    @Test fun singleLineUtf8LimitAndDisconnectedStatus() {
        assertTrue(client.validText("😀".repeat(1024)))
        assertFalse(client.validText("😀".repeat(1024) + "x"))
        assertTrue(client.validText(" "))
        listOf("", "  ", "\u3000", "\uD800", "a\nb", "x\u0000", "y\u0085", "z\u2028").forEach {
            assertEquals(Result.INVALID_INPUT, client.sendText(it))
        }
        assertEquals(Result.CONNECTION_FAILED, client.sendText("你好"))
    }
}
