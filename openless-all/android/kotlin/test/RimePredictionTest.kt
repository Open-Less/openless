package com.openless.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class RimePredictionTest {
    @Test fun countrySuffixKeepsPersonButNotUnrelatedSingles() {
        for (key in listOf("中国", "中國")) {
            val before = "我来自$key"
            assertEquals(key, RimePrediction.contextKey(before))
            val rows = RimePrediction.next(before, listOf("啊"), listOf("人", "企业", "人", "区", "啊"))
            assertEquals(listOf("人"), rows.filter { it.length == 1 })
            assertTrue(ImeChineseCandidateOrder.isStrictByLength(rows))
            assertTrue("人" !in RimePrediction.next("$before。", emptyList(), emptyList()))
        }
        assertTrue("人" !in RimePrediction.next("测试", emptyList(), listOf("人")))
    }

    @Test fun localFallbackKeepsMeaningfulSingleCharactersAndHonorsBoundaries() {
        assertEquals(listOf("再说", "联系", "见"), RimePrediction.next("那就回头", emptyList(), emptyList()))
        assertEquals("有空吗", RimePrediction.next("今天", emptyList(), emptyList()).first())
        assertEquals("我是", RimePrediction.next("大家好", emptyList(), emptyList()).first())
        assertEquals(emptyList<String>(), RimePrediction.next("今天。", emptyList(), emptyList()))
        assertEquals(listOf("world"), RimePrediction.next("hello ", listOf("world"), listOf("world")))
    }
    @Test fun fusionRewardsAgreementWithoutCountingDuplicatesOrErasingPersonalHistory() {
        val picks = RimePrediction.history("一起去北京") { key -> when (key) {
            "北京" -> listOf("出差" to 200.0)
            "京" -> listOf("错误" to 220.0)
            else -> emptyList()
        } }
        val rows = RimePrediction.next("一起去北京", listOf("旅游", "旅游", "啊"),
            listOf("旅游", "旅游", "!", "啊", "欢迎你", ""), picks)
        assertEquals(listOf("欢迎你", "出差", "旅游", "时间", "大学", "市"), rows)
        assertEquals(listOf("出差", "旅游"), RimePrediction.next("北京", listOf("旅游"), emptyList(), picks).filter { it in listOf("旅游", "出差") })
    }
    @Test fun movesOnlyExistingCandidatesAndPreservesDefault() {
        val rows = listOf("抱", "爆", "報", "报", "宝")
        assertEquals(listOf("抱", "报", "爆", "報", "宝"),
            RimePrediction.promote(rows, mapOf("报" to 0, "预报" to 1)))
    }

    @Test fun englishNextWordFollowsCompletedWordsAndFieldStarts() {
        assertEquals(listOf("you"), RimePrediction.englishNext("thank "))
        assertEquals(listOf("you", "a", "for"), RimePrediction.englishNext("thanks "))
        assertEquals(listOf("morning", "afternoon", "evening", "night", "luck", "idea"),
            RimePrediction.englishNext("good "))
        assertEquals(listOf("birthday", "new", "to", "with", "about"), RimePrediction.englishNext("happy "))
        // Field start yields starters; an unknown last word yields nothing rather
        // than a guess that would outrank the actor model.
        assertEquals(listOf("the", "i", "you", "we", "it", "this", "that", "and", "to", "a"),
            RimePrediction.englishNext(""))
        assertEquals(emptyList<String>(), RimePrediction.englishNext("zebra "))
        // Lookup is case-insensitive on the committed token.
        assertEquals(listOf("you"), RimePrediction.englishNext("Thank "))
        // Punctuation after the word does not change the completed token.
        assertEquals(listOf("you"), RimePrediction.englishNext("thank."))
    }

    @Test fun contextKeepsEightWholeCodePoints() {
        assertEquals("𠀀一二三四五六七", RimePrediction.append("天气𠀀一二三四五六", "七"))
    }

    @Test fun predictionCandidatesAreStrictlyLongToShortAndStableWithinEqualLength() {
        // Longer predicted phrases move ahead of short ones, while rows of the
        // same length keep the score/semantic order they were authored with.
        val hello = RimePrediction.next("你好", emptyList(), emptyList())
        assertEquals(listOf("很高兴认识你", "有什么事", "请问", "世界"), hello)
        assertTrue(ImeChineseCandidateOrder.isStrictByLength(hello))
        val today = RimePrediction.next("今天", emptyList(), emptyList())
        assertEquals(listOf("有空吗", "晚上", "下午", "上午", "天气"), today)
        assertTrue(ImeChineseCandidateOrder.isStrictByLength(today))
    }

    @Test fun longPhraseAndLongContextPredictionsAreTightlyCapped() {
        // Only two 3+ character phrases survive; shorter next-word entries fill the rest.
        val rows = RimePrediction.next("测试", listOf(
            "今天天气很好", "我们一起去吃饭", "你吃饭了吗", "明天一起出发吧", "出发", "好的"), emptyList())
        assertEquals(listOf("我们一起去吃饭", "今天天气很好", "出发", "好的"), rows)
        assertEquals(2, rows.count { it.codePointCount(0, it.length) >= 3 })
        // Once committed context grows beyond the 8-code-point window, the whole
        // prediction row is tightened to at most three entries.
        val longContext = RimePrediction.next("我们今天一起去公园散步吧",
            listOf("出发", "回家", "吃饭", "好的", "现在", "明天"), emptyList())
        assertEquals(listOf("出发", "回家", "吃饭"), longContext)
    }

    @Test fun predictionDropsBareParticlePaddingFromStructuralLayer() {
        // Structural grammar tails still feed the native reranker dictionary,
        // but bare particles/bound suffixes are not shown as prediction chips.
        assertEquals(emptyList<String>(), RimePrediction.next("他非常认真", emptyList(), emptyList()))
        assertEquals(emptyList<String>(), RimePrediction.next("明白了", emptyList(), emptyList()))
        // Curated continuations that legitimately contain the particle remain.
        assertEquals(listOf("大家了", "你了", "了"), RimePrediction.next("辛苦", emptyList(), emptyList()))
        assertTrue("吗" in RimePrediction.next("可以", emptyList(), emptyList()))
    }
}
