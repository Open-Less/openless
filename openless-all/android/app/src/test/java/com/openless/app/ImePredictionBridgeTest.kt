package com.openless.app

import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment

@RunWith(RobolectricTestRunner::class)
class ImePredictionBridgeTest {
    @Test fun boundedContextFeedsVisibleRowsAndDisabledLayersSkipNativeWork() {
        val app = RuntimeEnvironment.getApplication()
        val prefs = app.imeOptions()
        prefs.edit().putBoolean(ImeModelLayers.LIGHT, true).putBoolean(ImeModelLayers.GENERATE, false).commit()
        val calls = mutableListOf<List<String>>()
        var starts = 0
        val decoder = ImeLiveRimeDecoder(app, initialize = { starts++ }, executor = { it.run() },
            request = { op, session, prefix ->
                calls.add(listOf(op, session, prefix))
                JSONObject().put("candidates", JSONArray(listOf("预报", "", "预报", "变化", "情况")))
            })
        try {
            val before = "前文".repeat(20) + "𠀀一二三今天天气"
            val rows = decoder.predict(before).get()
            assertEquals(listOf(listOf("predict", "", "𠀀一二三今天天气")), calls)
            assertEquals(listOf("预报", "变化", "情况"), rows)
            assertEquals(1, RimePrediction.next(before, listOf("预报"), rows).count { it == "预报" })
            assertEquals(3, RimePrediction.next(before, emptyList(), rows).size)
            assertTrue("变化" in RimePrediction.next("今天天气", emptyList(), rows))
            prefs.edit().putBoolean(ImeModelLayers.LIGHT, false).commit()
            assertTrue(decoder.predict(before).get().isEmpty())
            assertEquals(1, starts)
            assertEquals(1, calls.size)
        } finally {
            decoder.close()
            prefs.edit().remove(ImeModelLayers.LIGHT).remove(ImeModelLayers.GENERATE).commit()
        }
    }
}
