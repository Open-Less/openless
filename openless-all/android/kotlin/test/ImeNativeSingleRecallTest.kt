package com.openless.app

import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test
import java.util.concurrent.CompletableFuture
import java.util.concurrent.TimeUnit

class ImeNativeSingleRecallTest {
    @Test fun nativeSessionProbesOnlyFirstSyllableAndChoosingSingleRetainsDraftTail() {
        val source = "wo'xiangqubeijing"
        val menu = CompletableFuture<List<ImeLiveRow>>()
        val adopted = CompletableFuture<String>()
        val stateScope = JSONObject(scope.toString()).put("session", "8")
        val snapshot = ImeLiveSnapshot(JSONObject().put("editor", "10").put("document_revision", "1")
            .put("selection", JSONObject().put("start", 0).put("end", 0)).put("field", "normal")
            .put("verified", true).put("composing_region", false).put("document", ""), "", "")
        val port = object : ImeLivePort {
            override fun capture() = CompletableFuture.completedFuture<ImeLiveSnapshot?>(snapshot)
            override fun legacyBackspace() = CompletableFuture.completedFuture(Unit)
            override fun execute(grant: JSONObject, claim: (ImeLiveSnapshot) -> Boolean): CompletableFuture<ImeLiveReceipt> =
                error("prefix must not write to editor")
        }
        val decoder = object : ImeLiveDecoder {
            override val fullPinyinRecall = true
            override fun decode(raw: String) = CompletableFuture.completedFuture(listOf("想去北京"))
        }
        fun native(op: String, handle: String, payload: String): String {
            val out = JSONObject().put("ok", true)
            if (op == "create") out.put("handle", "1")
            if (op == "capabilities") out.put("android_full_pinyin_v1", true)
                .put("rank", JSONObject().put("native_pinyin_ready", true))
            if (op != "dispatch" && op != "dispatch_revoked") return out.toString()
            val frame = JSONObject(payload)
            val cmd = frame.getJSONObject("command")
            val events = JSONArray()
            fun state(rows: JSONArray) = events.put(JSONObject().put("event", "state").put("scope", stateScope)
                .put("snapshot", JSONObject().put("revision", "3").put("raw", JSONObject().put("text", source))
                    .put("preferred", "5").put("candidates", rows)))
            when (cmd.getString("command")) {
                "edit_composition" -> state(JSONArray())
                "query_native_candidates" -> state(JSONArray().put(JSONObject().put("id", "5")
                    .put("text", "我想去北京").put("consume_end", source.length)))
                "text_candidates" -> {
                    check(cmd.getJSONObject("request").getString("raw") == "wo")
                    events.put(reply().getJSONArray("events").getJSONObject(0))
                }
                "lock_and_commit" -> error("not an actor grant")
            }
            return out.put("response", JSONObject().put("request", frame.getString("request"))
                .put("events", events).toString()).toString()
        }
        val model = ImeLiveSession(::native, port, decoder, { draft, rows, _ ->
            if (rows.any { it.text == "握" }) menu.complete(rows)
            if (draft.startsWith("握")) adopted.complete(draft)
        }, {})
        try {
            model.start("{}")
            model.input(source)
            val rows = menu.get(5, TimeUnit.SECONDS)
            assertEquals("5", rows.first().id)
            val single = rows.single { it.text == "握" }
            assertTrue(single.id.startsWith("segment:"))
            assertEquals(3, single.consumeEnd)
            model.choose(single)
            assertEquals("握xiangqubeijing", adopted.get(5, TimeUnit.SECONDS))
        } finally { model.close().get(5, TimeUnit.SECONDS) }
    }

    private val scope = JSONObject().put("generation", "1").put("revision", "3")
    private fun reply(): JSONObject {
        fun row(text: String, end: Int) = JSONObject().put("text", text).put("consume_end", end)
        val rows = JSONArray().put(row("我们", 2)).put(row("王", 1)).put(row("我", 2))
            .put(row("我", 2)).put(row("握", 2)).put(row("𠀀", 2)).put(row("a", 2))
        val result = JSONObject(scope.toString()).put("status", JSONObject.NULL).put("candidates", rows)
        return JSONObject().put("request", "9").put("events", JSONArray().put(
            JSONObject().put("event", "text_candidates").put("reply", result)))
    }

    @Test fun independentDictionaryRowsSurviveSentenceOnlyMenuAndAnotherDisplaySort() {
        val phrases = listOf("我想去北京", "我想去背景", "我想去北景", "我想去北井")
        val singles = requireNotNull(NativeFuzzyReply.singles(reply(), "9", scope, "wo"))
        assertEquals(listOf("我", "握", "𠀀"), singles)
        fun sort(rows: List<String>) = ImeChineseCandidateOrder.diverseHead(
            ImeChineseCandidateOrder.longSentence(rows) { it }) { it }
        val first = sort(phrases + singles)
        assertEquals(listOf("我想去北京", "我"), first.take(2))
        val expanded = sort(first + listOf("我想", "握香", "卧响"))
        assertEquals(listOf("我想去北京", "我想", "我"), expanded.take(3))
        assertEquals(expanded, sort(expanded))
        assertEquals(singles, expanded.filter { ImeChineseCandidateOrder.hanCount(it) == 1 })
    }

    @Test fun exactPrefixConsumptionIncludesExplicitSeparatorOnly() {
        for (source in listOf("woxiangqubeijing", "wo'xiangqubeijing")) {
            val first = requireNotNull(ImePinyinRecall.leading(source))
            assertEquals("wo", first)
            val tail = requireNotNull(ImePinyinRecall.remainder(source, first))
            assertEquals("xiangqubeijing", tail)
            assertEquals(if (source.contains("'")) 3 else 2, source.length - tail.length)
        }
    }

    @Test fun staleAndRejectedProbesCannotProduceRows() {
        assertNull(NativeFuzzyReply.singles(reply(), "10", scope, "wo"))
        assertNull(NativeFuzzyReply.singles(reply(), "9", JSONObject(scope.toString()).put("revision", "4"), "wo"))
        val denied = reply()
        denied.getJSONArray("events").put(JSONObject().put("event", "rejected"))
        assertNull(NativeFuzzyReply.singles(denied, "9", scope, "wo"))
    }
}
