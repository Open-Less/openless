package com.openless.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class ImeChineseCandidateOrderTest {
    @Test fun expandedMenuRespectsCompleteReadingAndExplicitSplits() {
        val tail = listOf("今天", "金田", "今", "进提案")
        assertEquals(tail, ImeChineseCandidateOrder.mergedPinyin("jintian", tail) { it })
        val rows = listOf("我今天", "我", "握今天", "我既难题啊", "我急")
        assertEquals(listOf("我今天", "握今天", "我急", "我"),
            ImeChineseCandidateOrder.mergedPinyin("wojintian", rows) { it })
        for (raw in listOf("wo'ji'nan'ti'a", "wjnta", "wojint"))
            assertEquals(rows.toSet(), ImeChineseCandidateOrder.mergedPinyin(raw, rows) { it }.toSet())
    }

    @Test fun singleSyllableLeaderKeepsItsGrantAheadOfLateCompletions() {
        for ((raw, labels) in listOf(
            "zai" to listOf("在", "再", "载", "灾", "宰", "仔", "栽", "在这里的", "障碍"),
            "gong" to listOf("功", "公", "工", "共", "贡", "供", "贡献值", "公司"),
            "shou" to listOf("受", "收", "手", "首", "授", "守", "收购", "授权方式"),
        )) {
            val grants = labels.withIndex().toList()
            val first = ImeChineseCandidateOrder.mergedPinyin(raw, grants.take(6)) { it.value }
            val expanded = ImeChineseCandidateOrder.mergedPinyin(raw, first + grants.drop(6)) { it.value }
            assertEquals(raw, grants, expanded)
            assertTrue(expanded.indices.all { expanded[it] === grants[it] })
        }
    }

    @Test fun singleHanLeaderDoesNotPinInitialsPartialOrSentenceMenus() {
        val rows = listOf("我", "我们", "我们今天", "我今天")
        for (raw in listOf("nh", "wj", "zg", "zh", "ch", "sh", "wjt", "wojt", "wojintian", "wo'jin'tian")) {
            assertEquals(raw, listOf("我们今天", "我今天", "我们", "我"),
                ImeChineseCandidateOrder.mergedPinyin(raw, rows) { it })
        }
        assertEquals(listOf("在这里的", "在这", "在"),
            ImeChineseCandidateOrder.mergedPinyin("zai", listOf("在这", "在", "在这里的")) { it })
    }

    @Test fun longSentenceMergesLateRowsWithoutChangingGrants() {
        val rows = listOf("今天天气很好", "今天", "进", "金", "浸提", "今天体", "今天天气很哈", "近体").withIndex().toList()
        val first = ImeChineseCandidateOrder.longSentence(rows.take(6)) { it.value }
        val result = ImeChineseCandidateOrder.longSentence(first + rows.drop(6)) { it.value }
        // 长拼接限额穿插: 最长两条领先，随后插入短词，短词不再排到全部长拼接之后。
        // 同组内仍按长度降序、相等保 provider 序，且对象引用不变（grant 不变）。
        assertEquals(listOf(0, 6, 1, 5, 4, 7, 2, 3), result.map { it.index })
        assertTrue(result.all { it === rows[it.index] })
    }

    @Test fun longSentenceKeepsShortWordsInFirstScreenAndFirstRowLongest() {
        val rows = listOf("你好世界欢迎您", "今天天气很好", "中国人民", "大家好朋友", "你好", "中国", "世界", "你")
        val ordered = ImeChineseCandidateOrder.longSentence(rows) { it }
        // 首选仍为最长行；长拼接最多领先两个即插入短词，短词在前六可见。
        assertEquals("你好世界欢迎您", ordered.first())
        assertTrue(ordered.take(6).any { ImeChineseCandidateOrder.hanCount(it) < 3 })
        assertEquals(ordered, ImeChineseCandidateOrder.longSentence(ordered) { it })
        assertEquals(rows.toSet(), ordered.toSet())
    }

    @Test fun chineseMenuIsStrictlyLongToShort() {
        val rows = listOf("你", "你好世界", "你好", "好", "欢迎来到北京")
        val ordered = ImeChineseCandidateOrder.byLengthDesc(rows)
        assertEquals(listOf("欢迎来到北京", "你好世界", "你好", "你", "好"), ordered)
        assertTrue(ImeChineseCandidateOrder.isStrictByLength(ordered))
    }

    @Test fun equalLengthKeepsProviderOrder() {
        val rows = listOf("你好", "中国", "世界")
        assertEquals(rows, ImeChineseCandidateOrder.byLengthDesc(rows))
    }

    @Test fun postDeleteAndRecoveryRefreshResortsWholeMenu() {
        // [cfix] candidateDeletion refresh + failure recovery previously
        // presented raw native order (short words first again). The fix
        // routes both through byLengthDesc; pin the contract here.
        val nativeAfterDelete = listOf("你", "大家好", "你好")
        val ordered = ImeChineseCandidateOrder.byLengthDesc(nativeAfterDelete)
        assertEquals(listOf("大家好", "你好", "你"), ordered)
        assertTrue(ImeChineseCandidateOrder.isStrictByLength(ordered))
        assertEquals(emptyList<String>(), ImeChineseCandidateOrder.byLengthDesc(emptyList()))
    }

    @Test fun crossPageAppendResortsWholeMenu() {
        // Page 1 already sorted; page 2 brings a longer word late.
        val page1 = ImeChineseCandidateOrder.byLengthDesc(listOf("你好", "你"))
        val merged = ImeChineseCandidateOrder.byLengthDesc(page1 + listOf("我", "大家好"))
        assertEquals(listOf("大家好", "你好", "你", "我"), merged)
        assertTrue(ImeChineseCandidateOrder.isStrictByLength(merged))
    }

    @Test fun nonChineseListUntouched() {
        val rows = listOf("hello", "hi", "world")
        assertEquals(rows, ImeChineseCandidateOrder.byLengthDesc(rows))
    }

    @Test fun mixedRowsSinkNonHanToTailNotByRawLength() {
        // jguard: the old mixed branch sorted by raw UTF-16 length, so
        // "hello" (5) outranked a 3-Han phrase and a long status row
        // sank below short Han words. Unified key: Han rows by Han
        // count desc, non-Han rows key 0 in stable relative order.
        val rows = listOf("hello", "中国人", "状态提示文字很长", "你好", "hi")
        val ordered = ImeChineseCandidateOrder.byLengthDesc(rows)
        assertEquals(listOf("状态提示文字很长", "中国人", "你好", "hello", "hi"), ordered)
        assertTrue(ImeChineseCandidateOrder.isStrictByLength(ordered))
    }

    @Test fun mixedHanLatinAndEnglishSinkBelowAnyPureHan() {
        // "中国a" is mixed (Han+Latin): hanCount keys 0, so even a 1-char pure
        // Han outranks it; a long English word likewise never outranks a
        // 2-char pure phrase. Equal-length pure rows keep provider order.
        val rows = listOf("中国a", "helloworld", "你", "中国", "世界")
        assertEquals(listOf("中国", "世界", "你", "中国a", "helloworld"),
            ImeChineseCandidateOrder.byLengthDesc(rows))
        assertEquals(0, ImeChineseCandidateOrder.lengthOf("中国a"))
        assertFalse(ImeChineseCandidateOrder.isChineseCandidate("中国a"))
        assertTrue(ImeChineseCandidateOrder.isChineseCandidate("中国"))
    }

    @Test fun predictionOrderIsStrictLongToShortAndStableForEqualLength() {
        // Prediction-mode display order: strictly longest first, equal length
        // rows retain the score order they arrived in.
        val rows = listOf("请问", "很高兴认识你", "有什么事", "世界")
        val ordered = ImeChineseCandidateOrder.predictionByLengthDesc(rows)
        assertEquals(listOf("很高兴认识你", "有什么事", "请问", "世界"), ordered)
        assertTrue(ImeChineseCandidateOrder.isStrictByLength(ordered))
        val equal = listOf("请问", "世界", "你好")
        assertEquals(equal, ImeChineseCandidateOrder.predictionByLengthDesc(equal))
        assertEquals(emptyList<String>(), ImeChineseCandidateOrder.predictionByLengthDesc(emptyList()))
    }

    @Test fun extensionBHanCountsByCodePointNotUtf16Length() {
        // U+20000 (Extension B) is one character in two UTF-16 code
        // units; "𐀀𐀀" (2 glyphs, UTF-16 length 4) must not outrank a
        // genuine 3-Han word, and must count as length 2.
        val extB = "\uD840\uDC00\uD840\uDC00"
        assertEquals(2, ImeChineseCandidateOrder.lengthOf(extB))
        assertEquals(0, ImeChineseCandidateOrder.lengthOf("hello"))
        val ordered = ImeChineseCandidateOrder.byLengthDesc(listOf(extB, "中国人"))
        assertEquals(listOf("中国人", extB), ordered)
    }

    @Test fun consecutiveThreeColumnLabelsFillEachRow() {
        val grid = ImeExpandedRows.build(2, columns = 4, columnWidth = 60, fullWidth = 240, lineHeight = 46,
            width = { 180 }, wrappedLines = { _, s -> if (s == 1) 3 else 1 }, graphemes = { 3 })
        assertEquals(4, grid.span[0])
        assertEquals(1, grid.lines[0])
        assertEquals(240, grid.width[0])
        assertEquals(46, grid.rowHeight[0])
        assertEquals(4, grid.span[1])
        assertEquals(1, grid.lines[1])
        assertEquals(1, grid.row[1])
        assertEquals(0, grid.left[1])
        assertEquals(240, grid.width[1])
        assertEquals(46, grid.rowHeight[1])
        assertTrue(grid.height == 46 * grid.rowCount)
    }

    @Test fun t9DecodeMergesPrefixBeyondFullExactBucketAndKeepsSpelling() {
        // 60 exact-bucket words (all 1-char, weights descending) would
        // have filled the old 48 cap alone, so no prefix phrase could
        // surface. With the widened 96 pool the exact rows and the
        // prefix phrase coexist, de-duplicated, and spelling is the
        // first row that carries one.
        fun stream(name: String) = when (name) {
            "rime/ice_8105.dict.yaml" -> (1..60).joinToString("\n") { i ->
                // single Han char U+4E00+i, t9 code '26', syllable 'an'
                "${Character.toChars(0x4E00 + i).joinToString("")}\tan\t${1000 - i}"
            }.byteInputStream()
            "rime/zh.tsv" -> "anan\t\u4e2d\u6587\t5000".byteInputStream()
            else -> "".byteInputStream()
        }
        val book = ImeChineseIndex("pinyin9") { stream(it) }
        val result = book.decode("26") // t9("an") = 2(A) + 6(M)
        assertTrue("exact rows present: ${result.words.size}", result.words.isNotEmpty())
        assertTrue("prefix phrase merged in: ${result.words}", result.words.contains("\u4e2d\u6587"))
        assertEquals(result.words.size, result.words.distinct().size)
        assertTrue("pool widened beyond old 48 cap", result.words.size > 48)
        assertEquals("an", result.spelling)
    }

    @Test fun probeDeadlineReturnsOriginalRowsWithoutProbing() {
        // jguard latency guard: an already-expired deadline must return
        // the original rows and never call decode, so a long sentence
        // cannot serially block the worker through the whole variant
        // list (the RPC path joins on this future inside probeMenu).
        val rows = listOf("原词")
        var probed = false
        val out = ImePinyinRecall.improve("nihaoo", rows, { true }, decode = {
            probed = true
            java.util.concurrent.CompletableFuture.completedFuture(listOf("你好"))
        }, deadlineNanos = System.nanoTime() - 1).get()
        assertFalse(probed)
        assertEquals(rows, out)
    }

    @Test fun exposureLeaseFollowsProviderResortButAppendsFreshRows() {
        // Cross-page re-sort: same exposed set, new order -> follow it.
        // A fresh row in the same offer still only appends (no insert),
        // which keeps ImeRoundOneContractsTest's pinned cases valid.
        data class Row(val identity: ImeCandidateIdentity)
        fun row(text: String) = Row(ImeCandidateIdentity(text, "rime-local", "idx:$text", 1))
        val lease = ImeExposureLease<Row> { it.identity }
        val a = row("你好"); val b = row("大家好")
        lease.offer("c", listOf(a, b)) { null }
        assertEquals(listOf(b, a), lease.offer("c", listOf(b, a)) { null })
        val fresh = Row(ImeCandidateIdentity("云词", "rime-cloud", "idx:-1", 2))
        assertEquals(listOf(b, a, fresh), lease.offer("c", listOf(b, fresh, a)) { null })
    }
}
