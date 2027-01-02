package com.openless.app

import android.text.SpannableString
import android.view.View
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.ExtractedText
import android.view.inputmethod.ExtractedTextRequest
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = android.app.Application::class)
class ImeIntermittentTypingTest {
    @Test fun delayedSelectionRequiresFreshProofAndRealMovesStillRevoke() {
        var caret = 2
        var available = true
        val connection = object : BaseInputConnection(View(RuntimeEnvironment.getApplication()), true) {
            override fun getExtractedText(request: ExtractedTextRequest?, flags: Int): ExtractedText? =
                if (!available) null else ExtractedText().apply {
                    text = SpannableString("你好")
                    selectionStart = caret; selectionEnd = caret
                    partialStartOffset = -1; partialEndOffset = -1
                }
        }
        val port = AndroidImeLivePort(connection, "7", { true }, { true })
        fun revision() = port.last!!.state.getLong("document_revision")
        assertNotNull(port.readNow())
        assertFalse(port.observeSelection(1, 1, -1, -1))
        assertEquals(1L, revision())
        caret = 1
        assertTrue(port.observeSelection(1, 1, -1, -1))
        assertEquals(2L, revision())
        assertFalse(port.observeSelection(1, 1, -1, -1))
        available = false
        assertTrue(port.observeSelection(0, 0, -1, -1))
        available = true
        assertNotNull(port.readNow())
        assertTrue(port.observeSelection(1, 1, 0, 1))
    }

    @Test fun staleGenerationAndTransientFailureRetryOnlyOnceWithoutReplacingNewerWork() {
        for (fault in listOf("generation", "transient", "persistent", "newer", "close")) {
            val queue = LinkedBlockingQueue<Runnable>()
            var creates = 0
            var generation = 1L
            lateinit var decoder: ImeLiveRimeDecoder
            var newer: java.util.concurrent.CompletableFuture<List<String>>? = null
            decoder = ImeLiveRimeDecoder(RuntimeEnvironment.getApplication(), initialize = {},
                generation = { generation }, executor = { queue.add(it) }, request = { op, _, _ ->
                    when (op) {
                        "create_exact" -> JSONObject().put("session", (++creates).toString())
                        "set_spelling" -> JSONObject().put("revision", 1)
                        "candidates" -> {
                            if (creates == 1 || fault == "persistent") {
                                when (fault) {
                                    "generation" -> generation++
                                    "newer" -> newer = decoder.decode("hao")
                                    "close" -> decoder.close()
                                }
                                if (fault != "generation") error("invalid private session")
                            }
                            JSONObject().put("revision", 1).put("candidates", JSONArray(listOf("好")))
                        }
                        "select_absolute" -> JSONObject().put("commit", if (creates == 1) "旧" else "好")
                        "destroy" -> JSONObject()
                        else -> error(op)
                    }
                })
            val first = decoder.decode("ni")
            queue.remove().run()
            assertEquals(fault, if (fault in listOf("generation", "transient")) listOf("好") else emptyList<String>(), first.get(1, TimeUnit.SECONDS))
            assertEquals(if (fault == "close") 1 else 2, creates)
            if (fault == "newer") assertEquals(listOf("好"), newer!!.get(1, TimeUnit.SECONDS))
            decoder.close()
            while (true) (queue.poll() ?: break).run()
        }
    }

    @Test fun sameActorMayQueueButCannotBypassUnknownOrAdmitAnotherWriter() {
        val owner = ImeWriterOwner()
        owner.beginWrite()
        assertTrue(owner.blocked)
        assertTrue(owner.canQueueTyping())
        owner.quarantine()
        owner.endWrite()
        assertFalse(owner.canQueueTyping())
        assertTrue(owner.blocked)
    }
}
