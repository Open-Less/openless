package com.openless.app

import org.junit.Assert.assertEquals
import org.junit.Test

class NativeFuzzySyllablesTest {
    @Test fun groupsAreIndependentAndReversible() {
        val ids = RimeFuzzyPinyin.groups.map { it.id }
        val pairs = listOf("zcs zi zhi", "zcs ci chi", "zcs si shi", "nl na la", "fh fa ha",
            "rl ran lan", "ang xian xiang", "ang guan guang", "eng fen feng", "ing jin jing")
        for (mask in 0 until (1 shl ids.size)) {
            val enabled = ids.filterIndexed { i, _ -> mask and (1 shl i) != 0 }.toSet()
            for (pair in pairs) {
                val (group, a, b) = pair.split(' ')
                assertEquals(pair, group in enabled, b in RimeFuzzyPinyin.nativeVariants(a, enabled))
                assertEquals(pair, group in enabled, a in RimeFuzzyPinyin.nativeVariants(b, enabled))
            }
        }
    }

    @Test fun excludesBoundariesAndIncompleteOrInvalidSpellings() {
        val all = RimeFuzzyPinyin.groups.map { it.id }.toSet()
        for (raw in listOf("", "n", "nihao", "xi'an", "Liu", "li2", "tiang", "tian"))
            assertEquals(raw, emptyList<String>(), RimeFuzzyPinyin.nativeVariants(raw, all))
    }
}
