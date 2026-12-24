package com.openless.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class ImeDisplaySegmentationTest {
    @Test fun displayFallbackDoesNotChangeDecoderUnits() {
        assertEquals("ksi", ImePinyinPrior.segmented("ksi"))
        assertEquals("nihaon", ImePinyinPrior.segmented("nihaon"))
    }

    @Test fun ksiSegmentsAtRealSyllableBoundaryWithoutPollutingRawEncoding() {
        assertEquals("k si", ImePinyinPrior.forDisplay("ksi"))
        val display = ImePinyinDisplay.from("ksi", "ksi")
        assertEquals("k'si", display.text)
        assertEquals("ksi", display.text.replace("'", ""))
        assertEquals(0, display.hit(0))
        assertEquals(1, display.hit(1))
        assertEquals(1, display.hit(2))
        assertEquals(2, display.hit(3))
        assertEquals(3, display.hit(4))
        for (i in 0..3) assertEquals(i, display.hit(display.caret(i)))
    }

    @Test fun completeTwoSyllableParsesBeatResidualEdgeParses() {
        assertEquals("di er", ImePinyinPrior.forDisplay("dier")) // was "die r"
        assertEquals("di nan", ImePinyinPrior.forDisplay("dinan")) // was "din an"
        assertEquals("bi er", ImePinyinPrior.forDisplay("bier")) // was "bie r"
        assertEquals("ji er", ImePinyinPrior.forDisplay("jier")) // was "jie r"
        assertEquals("li er", ImePinyinPrior.forDisplay("lier")) // was "lie r"
        assertEquals("xi en", ImePinyinPrior.forDisplay("xien")) // was "xie n"
        assertEquals("ti en", ImePinyinPrior.forDisplay("tien")) // was "tie n"
        assertEquals("bi ang", ImePinyinPrior.forDisplay("biang")) // was "bian g"
        assertEquals("cu ang", ImePinyinPrior.forDisplay("cuang")) // was "cuan g"
        assertEquals("du ao", ImePinyinPrior.forDisplay("duao")) // was "dua o"
        assertEquals("di nao", ImePinyinPrior.forDisplay("dinao")) // was "din ao"
        assertEquals("di nai", ImePinyinPrior.forDisplay("dinai")) // was "din ai"
        assertEquals("le nan", ImePinyinPrior.forDisplay("lenan")) // was "len an"
        assertEquals("te nan", ImePinyinPrior.forDisplay("tenan")) // was "ten an"
        assertEquals("yo nan", ImePinyinPrior.forDisplay("yonan")) // was "yon an"
        assertEquals("ti nan", ImePinyinPrior.forDisplay("tinan")) // was "tin an"

        assertEquals("dian", ImePinyinPrior.forDisplay("dian"))
    }

    @Test fun unfinishedEdgeSyllableKeepsExistingBoundaries() {
        assertEquals("ni hao n", ImePinyinPrior.forDisplay("nihaon"))
        assertEquals("ni hao sh", ImePinyinPrior.forDisplay("nihaosh"))
        assertEquals("ni'hao'n", ImePinyinDisplay.from("nihaon", "nihaon").text)
        assertEquals("xian", ImePinyinPrior.forDisplay("xian"))
        assertEquals("wo xiang qu bei jing", ImePinyinPrior.forDisplay("woxiangqubeijing"))
        assertEquals("ni hao", ImePinyinPrior.forDisplay("nihao"))
        assertEquals("ks", ImePinyinPrior.forDisplay("ks"))
        assertEquals("nzh", ImePinyinPrior.forDisplay("nzh"))
        assertEquals("nh", ImePinyinPrior.forDisplay("nh"))
        assertEquals("niksihao", ImePinyinPrior.forDisplay("niksihao"))
        assertFalse(ImePinyinPrior.forDisplay("ksi").split(' ').all(ImePinyinPrior::complete))
        assertTrue(ImePinyinPrior.forDisplay("nihao").split(' ').all(ImePinyinPrior::complete))
    }
}
