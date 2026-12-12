package com.openless.app

import java.net.HttpURLConnection
import java.net.URL
import org.junit.Assert.*
import org.junit.Test

class WanxiangHttpSourceTest {
    private class Response(url: URL, private val status: Int, private val location: String? = null, private val size: Long = 4) : HttpURLConnection(url) {
        var closed = false
        override fun connect() {}
        override fun disconnect() { closed = true }
        override fun usingProxy() = false
        override fun getResponseCode() = status
        override fun getHeaderField(name: String) = if (name == "Location") location else null
        override fun getContentLengthLong() = size
        override fun getInputStream() = "test".byteInputStream()
    }
    @Test fun followsOfficialHttpsRedirectWithoutCachingSignedUrl() {
        val responses = mutableListOf<Response>()
        val source = WanxiangHttpSource("https://github.com/model", 4, { url ->
            Response(url, if (responses.isEmpty()) 302 else 200, "https://release-assets.githubusercontent.com/model?signature=secret").also { responses.add(it) }
        })
        assertEquals("test", source.connect().bufferedReader().readText())
        assertEquals(2, responses.size); assertTrue(responses.first().closed)
        assertTrue(responses.all { !it.instanceFollowRedirects && !it.useCaches && it.readTimeout >= 60_000 })
        source.close(); assertTrue(responses.last().closed)
    }
    @Test fun rejectsHttpDowngradeLoopsHttpErrorsAndWrongLength() {
        for ((status, location, size) in listOf(Triple(302, "http://host/model", 4L), Triple(302, "/loop", 4L), Triple(403, null, 4L), Triple(200, null, 5L))) {
            var opens = 0
            val source = WanxiangHttpSource("https://host/model", 4, { url -> opens++; Response(url, status, location, size) })
            try { source.connect(); fail("must reject $status $location $size") } catch (expected: IllegalStateException) { assertFalse(expected.message.isNullOrBlank()) }
            finally { source.close() }
            assertTrue(opens <= 6)
        }
    }
    @Test fun cancelPreventsConnectionUntilNewDownload() {
        val source = WanxiangHttpSource("https://host/model", 4, { Response(it, 200) })
        source.cancel()
        try { source.connect(); fail() } catch (_: java.util.concurrent.CancellationException) {}
        source.reset(); source.connect().close(); source.close()
    }
}
