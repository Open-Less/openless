package com.openless.app

import org.junit.Assert.assertEquals
import org.junit.Test

class RimePredictionTest {
    @Test fun localFallbackKeepsMeaningfulSingleCharactersAndHonorsBoundaries() {
        assertEquals("见", RimePrediction.next("那就回头", emptyList(), emptyList()).first())
        assertEquals("晚上", RimePrediction.next("今天", emptyList(), emptyList()).first())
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
        assertEquals(listOf("出差", "旅游", "时间", "大学", "市", "欢迎你"), rows)
        assertEquals(listOf("出差", "旅游"), RimePrediction.next("北京", listOf("旅游"), emptyList(), picks).filter { it in listOf("旅游", "出差") })
    }
    @Test fun movesOnlyExistingCandidatesAndPreservesDefault() {
        val rows = listOf("抱", "爆", "報", "报", "宝")
        assertEquals(listOf("抱", "报", "爆", "報", "宝"),
            RimePrediction.promote(rows, mapOf("报" to 0, "预报" to 1)))
    }

    @Test fun contextKeepsEightWholeCodePoints() {
        assertEquals("𠀀一二三四五六七", RimePrediction.append("天气𠀀一二三四五六", "七"))
    }
}
