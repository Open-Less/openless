package com.openless.app

import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import java.util.concurrent.Executor

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29])
class ImeToolWubiTest {
    @Test fun bundledToolDictionariesStaySeparateWithoutPinyinSessions() {
        for ((scheme, code, other) in listOf(Triple("wubi86", "trnt", "trny"), Triple("wubi98", "trny", "trnt"))) {
            val decoder = ImeLiveRimeDecoder(RuntimeEnvironment.getApplication(), scheme = scheme,
                executor = Executor { it.run() }, initialize = { error("unexpected init") },
                request = { op, _, _ -> error("unexpected bridge $op") })
            assertTrue("$scheme $code", "我" in decoder.decode(code).join())
            assertFalse("我" in decoder.decode(other).join())
            assertTrue("中国" in decoder.decode("khlg").join())
            assertTrue(decoder.decode("khlga").join().isEmpty())
            val first = decoder.decode("w").join()
            val next = requireNotNull(decoder.nextOffset("w"))
            assertEquals(first.size, next)
            val page = decoder.decodePage("w", next, false).join()
            assertTrue(page.whole.isNotEmpty())
            assertTrue(first.intersect(page.whole.toSet()).isEmpty())
        }
    }
}
