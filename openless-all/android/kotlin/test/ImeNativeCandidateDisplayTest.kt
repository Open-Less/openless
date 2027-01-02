package com.openless.app

import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test

class ImeNativeCandidateDisplayTest {
    @Test fun mergedMenuKeepsVerifiedPrefixesAheadOfAlternativesAfterPaging() {
        val raw = "woxiangqubeijing"
        val first = row("1", "我想去北京")
        val alt = row("2", "我想去背景")
        val literal = row("0", raw)
        val bad = row("3", "我想去", 8)
        val short = row("segment:0", "我想", 7)
        val word = row("segment:1", "我想去", 9)
        fun menu(rows: List<JSONObject>) = ImeChineseCandidateOrder.liveMenu(raw, rows,
            { it.optInt("consume_end", -1) }) { it.getString("text") }
        val merged = menu(listOf(first, alt, bad, literal, short, word))
        assertEquals(listOf(first, word, short, literal, alt, bad), merged)
        assertSame(word, merged[1])
        assertEquals("beijing", raw.drop(merged[1].getInt("consume_end")))
        val more = menu(merged + row("4", "我向去北京"))
        assertEquals(merged.take(4), more.take(4))
        assertEquals(more, menu(more))
    }

    @Test fun sentencePrefixesKeepTheirExactGrants() {
        fun check(raw: String, top: String, alt: String, longer: String, end: Int, short: String, cut: Int) {
            val first = row("1", top, raw.length)
            val other = row("2", alt, raw.length)
            val bad = row("3", longer, end - 1)
            val a = row("4", short, cut)
            val b = row("5", longer, end)
            val ordered = ImeChineseCandidateOrder.nativeMenu(raw, listOf(first, other, bad, a, b))
            assertEquals(listOf(first, b, a, other, bad), ordered)
            assertSame(b, ordered[1])
            assertSame(a, ordered[2])
        }
        check("woxiangqubeijing", "我想去北京", "我想去背景", "我想去", 9, "我想", 7)
        check("jintiantianqihenhao", "今天天气很好", "今天天气很号", "今天天气", 13, "今天天", 11)
    }

    @Test fun firstPageRestoresOnlyAnAuthorizedFirstSyllableAndKeepsTheOtherHandles() {
        for ((raw, end) in listOf("nihao" to 2, "ni'hao" to 3)) {
            val words = listOf("你好", "拟好", "尼好", "泥好", "腻好", "逆好").mapIndexed { i, text ->
                row(i.toString(), text, raw.length)
            }
            val prefix = row("71", "你", end)
            val wrong = row("72", "你", end - 1)
            val ordered = ImeChineseCandidateOrder.nativeMenu(raw, words + wrong + prefix)
            assertEquals(words.take(5) + prefix + words.last() + wrong, ordered)
            assertSame(prefix, ordered[5])
            assertEquals(end, ordered[5].getInt("consume_end"))
            assertEquals(words + wrong, ImeChineseCandidateOrder.nativeMenu(raw, words + wrong))
            val mixed = words.take(5) + row("73", "hello", raw.length) + words.last() + prefix
            assertEquals(mixed, ImeChineseCandidateOrder.nativeMenu(raw, mixed))
        }
    }

    private fun row(id: String, text: String, end: Int? = null) = JSONObject()
        .put("id", id).put("text", text).also { if (end != null) it.put("consume_end", end) }

    @Test fun inferredSplitDoesNotOverrideFullyConsumedSupplementaryLeader() {
        val first = row("1", "𰻝", 5)
        val word = row("2", "变革", 5)
        assertSame(first, ImeChineseCandidateOrder.nativeMenu("biang", listOf(first, word)).first())
        assertSame(word, ImeChineseCandidateOrder.nativeMenu("biang", listOf(row("3", "𰻝", 4), word)).first())
        val split = row("4", "比昂", 6)
        assertSame(split, ImeChineseCandidateOrder.nativeMenu("bi'ang", listOf(row("5", "𰻝", 6), split)).first())
    }

    @Test fun completeTwoSyllablesPrecedeExtraCompletionWithOriginalObjects() {
        val rows = listOf(row("91", "你好啊", 5), row("17", "你好", 5), row("4", "拟好", 5), row("8", "你", 2))
        val ordered = ImeChineseCandidateOrder.nativeSpelling("nihao", rows)
        assertEquals(listOf("17", "4", "91", "8"), ordered.map { it.getString("id") })
        assertSame(rows[1], ordered[0])
        assertSame(rows[2], ordered[1])
    }

    @Test fun echoedTailIsNotAConversionAndOtherLabelsKeepTheirHandles() {
        val keep = listOf(row("1", "你好", 5), row("2", "中文App", 6), row("3", "on", 6), row("4", "你好啊", 6))
        val mixed = row("5", "你哈on", 6)
        assertEquals(keep, ImeChineseCandidateOrder.nativeMenu("nihaon", keep + mixed))
        assertEquals(listOf(mixed), ImeChineseCandidateOrder.nativeMenu("nihaon", listOf(mixed)))
        val rare = row("8", "𰻝", 5)
        assertEquals(listOf(rare), ImeChineseCandidateOrder.nativeMenu("biangon", listOf(rare, row("9", "𰻝on", 7))))
        val first = row("6", "d", 1)
        assertEquals(listOf(first), ImeChineseCandidateOrder.nativeMenu("d'", listOf(first, row("7", "d", 2))))
    }

    @Test fun trailingNPrefersOnlyMatchingAuthorizedPrefixNotShorterHomographs() {
        val first = row("1", "你好唔", 6)
        val short = row("19", "你好", 3)
        val exact = row("14", "你好", 5)
        val rows = listOf(first, short, exact)
        assertEquals(listOf(exact, first, short), ImeChineseCandidateOrder.nativeMenu("nihaon", rows))
        assertEquals(rows.take(2), ImeChineseCandidateOrder.nativeMenu("nihaon", rows.take(2)))
        assertEquals(rows, ImeChineseCandidateOrder.nativeMenu("nihao'n", rows))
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
