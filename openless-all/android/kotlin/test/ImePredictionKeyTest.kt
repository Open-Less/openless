package com.openless.app

import org.junit.Assert.assertEquals
import org.junit.Test

class ImePredictionKeyTest {
    @Test fun mergedRowsConvertTogetherAndKeepFirstOccurrence() {
        val rows = listOf("預報", "变化", "预报", "OpenLess")
        val visible = RimePrediction.traditionalRows(rows) { op, handle, payload ->
            assertEquals("prediction_traditional", op)
            assertEquals("", handle)
            assertEquals(org.json.JSONArray(rows).toString(), payload)
            """{"ok":true,"rows":["預報","變化","預報","OpenLess"]}"""
        }
        assertEquals(listOf("預報", "變化", "OpenLess"), visible)
        assertEquals(rows, RimePrediction.traditionalRows(rows) { _, _, _ -> """{"ok":true,"rows":["預報"]}""" })
        assertEquals(rows, RimePrediction.traditionalRows(rows) { _, _, _ -> error("old core") })
    }

    @Test fun convertsOnlyLastEightScalars() {
        val result = RimePrediction.lookupKey("前文𠀀一二三今天天氣") { op, handle, key ->
            assertEquals("prediction_key", op)
            assertEquals("", handle)
            assertEquals("𠀀一二三今天天氣", key)
            """{"ok":true,"key":"𠀀一二三今天天气"}"""
        }
        assertEquals("𠀀一二三今天天气", result)
    }

    @Test fun invalidOrOldCorePreservesOriginalSuffix() {
        for (reply in listOf("{}", "bad", """{"ok":false,"key":"中国"}""", """{"ok":true,"key":"123456789"}""")) {
            assertEquals("中國", RimePrediction.lookupKey("中國") { _, _, _ -> reply })
        }
        assertEquals("中國", RimePrediction.lookupKey("中國") { _, _, _ -> throw UnsatisfiedLinkError() })
        assertEquals("abcdefgh", RimePrediction.lookupKey("中abcdefgh") { _, _, _ -> throw AssertionError() })
    }
}
