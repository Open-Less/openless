package com.openless.app

import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class NativeFuzzyReplyTest {
    private val scope = JSONObject().put("generation", "7").put("revision", "8")
    private fun row(text: String, end: Int) = JSONObject().put("text", text).put("consume_end", end)
    private val rows = JSONArray().put(row("脏", 5)).put(row("张三", 5)).put(row("章", 2)).put(row("张", 5))
    private val result = JSONObject(scope.toString()).put("status", JSONObject.NULL).put("candidates", rows)
    private val events = JSONArray().put(JSONObject().put("event", "text_candidates").put("reply", result))
    private val response = JSONObject().put("request", "9").put("events", events)
    private fun first() = NativeFuzzyReply.first(response, "9", scope, "zhang", setOf("脏"))

    @Test fun lockedPhraseRequiresFullSpanAndExactUnitCount() {
        rows.put(row("我先", 7)).put(row("我西安", 7)).put(row("我想", 6))
        assertEquals(listOf("我先"), NativeFuzzyReply.matching(response, "9", scope, "wo'xian", 2))
        assertNull(NativeFuzzyReply.matching(response, "8", scope, "wo'xian", 2))
    }

    @Test fun onlyNovelWholeSingleHanLabels() {
        assertEquals("张", first())
        rows.getJSONObject(3).put("consume_end", 5.1)
        assertNull(first())
    }

    @Test fun rejectsStaleOrRejectedReplies() {
        for (key in listOf("generation", "revision")) {
            result.put(key, "99")
            assertNull(first())
            result.put(key, scope.getString(key))
        }
        result.put("status", "native_unsupported")
        assertNull(first())
        result.put("status", JSONObject.NULL)
        response.put("request", "10")
        assertNull(first())
        response.put("request", "9")
        events.put(JSONObject().put("event", "rejected"))
        assertNull(first())
    }
}
