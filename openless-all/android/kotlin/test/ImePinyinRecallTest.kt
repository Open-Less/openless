package com.openless.app

import org.junit.Assert.*
import org.junit.Test
import java.util.concurrent.CompletableFuture
import java.util.concurrent.TimeUnit

class ImePinyinRecallTest {
    @Test fun rawEchoIsHiddenButRealEnglishAndChineseRemain() {
        val rows = listOf("HEL", "hel", "hello", "help", "合理")
        assertEquals(listOf("hello", "help", "合理"), rows.filter { ImePinyinRecall.showCandidate("hel", it) })
    }

    @Test fun missingWholePhraseKeepsOnlySingleHanAndConsumesJustFirstSyllable() {
        val probes = mutableListOf<String>()
        val result = ImePinyinRecall.fallback("nivvv", listOf(listOf("NIVVV", "nice")), { true }) { prefix ->
            probes += prefix
            CompletableFuture.completedFuture(if (prefix == "ni") listOf("你", "泥", "你好", "NI", "你") else emptyList())
        }.get(5, TimeUnit.SECONDS)
        assertEquals(listOf("nivv", "niv", "ni"), probes)
        assertEquals(ImePinyinRecall.Prefix(2, listOf("你", "泥")), result)
    }

    @Test fun explicitSeparatorBelongsToConsumedPrefix() {
        val result = ImePinyinRecall.fallback("ni'vvv", listOf(emptyList()), { true }) { prefix ->
            assertEquals("ni", prefix)
            CompletableFuture.completedFuture(listOf("你"))
        }.get(5, TimeUnit.SECONDS)
        assertEquals(ImePinyinRecall.Prefix(3, listOf("你")), result)
    }

    @Test fun canBackOffToOneInitialAndIgnoresStaleReplies() {
        val result = ImePinyinRecall.fallback("hvv", emptyList(), { true }) { prefix ->
            CompletableFuture.completedFuture(if (prefix == "h") listOf("好", "和") else emptyList())
        }.get(5, TimeUnit.SECONDS)
        assertEquals(ImePinyinRecall.Prefix(1, listOf("好", "和")), result)
        val pending = CompletableFuture<List<String>>()
        var current = true
        val stale = ImePinyinRecall.fallback("hvv", emptyList(), { current }) { pending }
        current = false
        pending.complete(listOf("好"))
        assertNull(stale.get(5, TimeUnit.SECONDS))
    }

    @Test fun initialOnlyWholePhrasesAndExactSingleSyllablesDoNotTriggerFallback() {
        for ((input, text) in listOf("hspg" to "红烧排骨", "zgr" to "中国人", "shuo" to "说", "hspg!" to "红烧排骨!")) {
            val value = ImePinyinRecall.fallback(input, listOf(listOf(text)), { true }) { error("Unexpected prefix probe") }
            assertNull(value.get(5, TimeUnit.SECONDS))
        }
    }
}
