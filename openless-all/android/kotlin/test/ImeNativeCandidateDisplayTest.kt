package com.openless.app

import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test

class ImeNativeCandidateDisplayTest {
    private fun row(id: String, text: String, end: Int? = null) = JSONObject()
        .put("id", id).put("text", text).also { if (end != null) it.put("consume_end", end) }

    @Test fun completeTwoSyllablesPrecedeExtraCompletionWithOriginalObjects() {
        val rows = listOf(row("91", "你好啊", 5), row("17", "你好", 5), row("4", "拟好", 5), row("8", "你", 2))
        val ordered = ImeChineseCandidateOrder.nativeSpelling("nihao", rows)
        assertEquals(listOf("17", "4", "91", "8"), ordered.map { it.getString("id") })
        assertSame(rows[1], ordered[0])
        assertSame(rows[2], ordered[1])
    }

    @Test fun latinFragmentsKeepTheirSlotsAndProviderOrder() {
        val rows = listOf(row("1", "你好啊", 5), row("2", "abcxyz", 5), row("3", "你好", 5), row("4", "hello", 5))
        val ordered = ImeChineseCandidateOrder.nativeSpelling("nihao", rows)
        assertEquals(listOf("3", "2", "1", "4"), ordered.map { it.getString("id") })
        assertSame(rows[1], ordered[1])
        assertSame(rows[3], ordered[3])
    }

    @Test fun missingOrPartialBoundaryCannotBecomeCompleteByCharacterCount() {
        val rows = listOf(row("1", "你好啊", 5), row("2", "你好", 3), row("3", "拟好"))
        assertEquals(rows, ImeChineseCandidateOrder.nativeSpelling("nihao", rows))
    }

    @Test fun sameTextWithDifferentBoundariesKeepsBothOriginalHandles() {
        val partial = row("partial", "你好", 3)
        val complete = row("complete", "你好", 5)
        val ordered = ImeChineseCandidateOrder.nativeSpelling("nihao", listOf(partial, complete))
        assertSame(complete, ordered[0])
        assertSame(partial, ordered[1])
        assertEquals(3, partial.getInt("consume_end"))
        assertEquals(5, complete.getInt("consume_end"))
    }

    @Test fun partialFinalSyllableDoesNotClaimCompleteTwoSyllables() {
        val rows = listOf(row("1", "你好啊", 3), row("2", "你好", 3))
        assertEquals(rows, ImeChineseCandidateOrder.nativeSpelling("nih", rows))
    }

    @Test fun unrelatedInputAndLongSentencesKeepProviderOrder() {
        val rows = listOf(row("1", "一二三四", 3), row("2", "你好", 3), row("3", "你", 1))
        assertEquals(rows, ImeChineseCandidateOrder.nativeSpelling("nh", rows))
        assertEquals(rows, ImeChineseCandidateOrder.nativeSpelling("hello", rows))
        assertEquals(rows, ImeChineseCandidateOrder.nativeSpelling("nihaoshijienihaoshijie", rows))
    }
}
