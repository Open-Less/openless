package com.openless.app

import com.openless.app.ImeComputerConnection.Result
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test

class ImeComputerConnectionTest {
    private val client = ImeComputerConnection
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
        listOf("", " ", "\uD800", "a\nb", "x\u0000", "y\u0085", "z\u2028").forEach {
            assertEquals(Result.INVALID_INPUT, client.sendText(it))
        }
        assertEquals(Result.CONNECTION_FAILED, client.sendText("你好"))
    }
}
