package com.openless.app

import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test
import java.util.concurrent.CompletableFuture
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit

/** Exercise the actual session worker without requiring a desktop JNI library.
 * The fake transport stops at the write request; it cannot grant a host write. */
class ImeD4LiveTest {
    internal class Transport(tool: Boolean = false, private val panel: ImeLivePort? = null, translation: Boolean = false, private val hostWrites: Boolean = false) : ImeLivePort, ImeLiveDecoder {
        private var grant: JSONObject? = null
        val cleared = LinkedBlockingQueue<Boolean>()
        val sources = LinkedBlockingQueue<String>()
        val writes = LinkedBlockingQueue<String>()
        val rows = LinkedBlockingQueue<List<ImeLiveRow>>()
        val statuses = LinkedBlockingQueue<String>()
        val targets = LinkedBlockingQueue<String>()
        val claims = LinkedBlockingQueue<JSONObject>()
        var response = """{"ok":true,"value":"润色结果。"}"""
        var documentRevision = "1"
        private var draft = ""
        private var revision = 0
        private var preview = ""
        private fun native(op:String, handle:String, payload:String):String {
            if (op == "create") return """{"ok":true,"handle":"actor"}"""
            if (op == "take" && grant != null) return JSONObject().put("ok", true).put("write", grant).toString().also { grant = null }
            if (op != "dispatch") return """{"ok":true}"""
            check(handle == "actor")
            val command = JSONObject(payload).getJSONObject("command")
            val events = JSONArray()
            when (command.getString("command")) {
                "refresh_context", "edit_composition" -> {
                    if (command.has("composition")) draft = command.getString("composition") else draft += command.getString("text")
                    val snapshot = JSONObject().put("revision", (++revision).toString()).put("raw", JSONObject().put("text", draft))
                        .put("preferred", "0").put("candidates", JSONArray())
                    events.put(JSONObject().put("event", "state").put("scope", JSONObject()).put("snapshot", snapshot))
                }
                "lock_and_commit" -> {
                    check(command.getString("candidate") == "0" && command.getString("revision") == revision.toString())
                    if (hostWrites) grant = JSONObject().put("kind", "commit").put("text", draft)
                        .put("consume_end", draft.length).put("token", JSONObject().put("id", "1"))
                    else writes.add(draft)
                }
                "plan_host_candidates" -> events.put(JSONObject().put("event", "pro_planned").put("ticket", "local").put("queries", JSONArray()))
                "plan_ai" -> {
                    check(command.getString("operation") == "polish")
                    sources.add(draft)
                    if (draft.isNotBlank()) events.put(JSONObject().put("event","ai_queued").put("ticket","once")
                        .put("selection",false).put("source",draft))
                }
                "publish_ai" -> if (!command.isNull("text")) {
                    preview = command.getString("text")
                    events.put(JSONObject().put("event","ai_preview"))
                }
                "apply_ai" -> {
                    check(command.getString("ticket") == "once" && command.getString("action") == "insert")
                    writes.add(preview)
                    if (panel != null) grant = JSONObject().put("text", preview).put("token", JSONObject().put("id", "1"))
                        .put("replace", JSONObject().put("start", 0).put("end", 0))
                }
                "ack_host_write" -> events.put(JSONObject().put("event", "acked").put("token", command.getJSONObject("token"))
                    .put("outcome", command.getString("outcome")))
                "plan_translation" -> {
                    sources.add(draft)
                    events.put(JSONObject().put("event", "translation_queued").put("delay_ms", 0).put("ticket", "translate"))
                }
                "publish_translation" -> {
                    events.put(JSONObject().put("event", "translation_preview"))
                }
            }
            return JSONObject().put("ok",true).put("response",JSONObject().put("events",events).toString()).toString()
        }
        val model = ImeLiveSession(::native, panel ?: this, this, { raw, choices, _ ->
            if (hostWrites && writes.isNotEmpty() && raw.isEmpty() && choices.isEmpty()) cleared.add(true)
            if (choices.any { it.id == "math:result" }) rows.add(choices)
        }, {}, proConfig = """{"ai_panel":true,"tool_editor":$tool,"translation":$translation,"translation_cloud":$translation}""",
            studio = { targets.add(it.target); statuses.add(if (translation) it.status else it.aiStatus) },
            cloudTranslate = { _, frame ->
                claims.add(JSONObject(frame).getJSONObject("command")); """{"ok":true,"value":"Translated"}"""
            }, cloudAi = { handle, frame ->
            check(handle == "actor")
            claims.add(JSONObject(frame).getJSONObject("command")); response
        })
        init { model.start("{}") }
        override fun capture() = CompletableFuture.completedFuture<ImeLiveSnapshot?>(ImeLiveSnapshot(JSONObject()
            .put("editor","1").put("document_revision",documentRevision).put("selection",JSONObject().put("start",0).put("end",0)),"",""))
        override fun execute(grant: JSONObject, claim: (ImeLiveSnapshot) -> Boolean): CompletableFuture<ImeLiveReceipt> {
            check(hostWrites && claim(checkNotNull(capture().get())))
            writes.add(grant.getString("text"))
            return CompletableFuture.completedFuture(ImeLiveReceipt("applied", capture().get(), ""))
        }
        override fun legacyBackspace() = CompletableFuture.completedFuture(Unit)
        override fun decode(raw:String) = CompletableFuture.completedFuture(emptyList<String>())
    }

    @Test fun chineseToEnglishSwitchCommitsQueuedRawPinyinAndClearsCandidates() {
        val t = Transport(hostWrites = true)
        try {
            t.model.input("ni")
            t.model.input("hao")
            assertTrue(t.model.finishPinyinForSwitch().get(3, TimeUnit.SECONDS))
            assertEquals(listOf("nihao"), t.writes.toList())
            assertTrue(!t.model.hasDraft())
            assertEquals(true, t.cleared.poll(3, TimeUnit.SECONDS))
        } finally { t.model.close() }
    }

    @Test fun draftMathOffersTwoRowsWithoutEqualsAndUsesLiteralWriteNotProvider() {
        for (index in 0..1) {
            val t = Transport()
            try {
                t.model.input("6.3×2")
                val candidates = checkNotNull(t.rows.poll(3, TimeUnit.SECONDS))
                assertEquals(listOf("=12.6", "6.3×2=12.6"), candidates.map { it.text })
                assertTrue(t.writes.isEmpty()); t.model.choose(candidates[index])
                assertEquals(if(index==0) "12.6" else "6.3×2=12.6", t.writes.poll(3, TimeUnit.SECONDS))
                assertTrue(t.claims.isEmpty())
            } finally { t.model.close() }
        }
    }

    @Test fun extensionSendsClaimOnceAndUsesOnlyTheMatchingPublishedResult() {
        val t = Transport(tool = true)
        try {
            t.model.editToolSource("待润色的草稿"); t.model.sendToolPolish()
            val command = checkNotNull(t.claims.poll(3,TimeUnit.SECONDS))
            assertEquals("claim_ai",command.getString("command")); assertEquals("once",command.getString("ticket"))
            assertEquals("润色结果。",t.writes.poll(3,TimeUnit.SECONDS)); assertTrue(t.claims.isEmpty())
        } finally { t.model.close() }
    }

    @Test fun malformedOrFailedProviderRepliesNeverInsertNullOrAStalePreview() {
        for (response in listOf("""{"ok":true,"value":null}""", """{"ok":false,"value":"失败"}""", "invalid")) {
            val t = Transport(tool = true)
            try {
                t.response = response; t.model.editToolSource("保留原文"); t.model.sendToolPolish()
                assertNotNull(t.claims.poll(3, TimeUnit.SECONDS))
                var status = t.statuses.poll(3, TimeUnit.SECONDS)
                while (status != null && !status.contains("失败")) status = t.statuses.poll(3, TimeUnit.SECONDS)
                assertNotNull(status); assertTrue(t.writes.isEmpty())
            } finally { t.model.close() }
        }
    }
}
