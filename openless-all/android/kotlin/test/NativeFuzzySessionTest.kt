package com.openless.app

import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test
import java.util.concurrent.CompletableFuture
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit

class NativeFuzzySessionTest {
    @Test fun explicitTapUsesNewActorHandle() = exercise(false)
    @Test fun disablingAfterRenderPreventsWrite() = exercise(true)
    @Test fun deniedTailDoesNotReappearOrWrite() = exercise(false, deny = true)

    @Test fun deniedPackDoesNotReappearOrWrite() = exercise(false, deny = true, pack = true)

    @Test fun disableDuringPublicationPreventsCommit() = exercise(false, revoke = true)
    @Test fun packRemovedDuringPublicationPreventsCommit() = exercise(false, pack = true, revoke = true)

    private fun exercise(disable: Boolean, deny: Boolean = false, pack: Boolean = false, revoke: Boolean = false) {
        val menus = LinkedBlockingQueue<List<ImeLiveRow>>()
        val done = LinkedBlockingQueue<String>()
        val calls = mutableListOf<String>()
        val writes = mutableListOf<String>()
        val scope = JSONObject().put("session", "1").put("generation", "2").put("revision", "3")
        val token = JSONObject().put("id", "7")
        fun candidate(id: String, text: String, end: Int) = JSONObject().put("id", id).put("text", text).put("consume_end", end)
        var revision = 4
        fun state(row: JSONObject) = JSONObject().put("event", "state").put("scope", scope).put("snapshot",
            JSONObject().put("revision", revision.toString()).put("raw", JSONObject().put("text", "zang"))
                .put("preferred", "5").put("candidates", JSONArray().put(row)))
        fun native(op: String, handle: String, payload: String): String {
            val out = JSONObject().put("ok", true)
            when (op) {
                "create" -> out.put("handle", "1")
                "capabilities" -> out.put("android_full_pinyin_v1", true).put("rank", JSONObject().put("native_pinyin_ready", true))
                "take" -> out.put("write", JSONObject().put("text", "张").put("token", token))
                "claim" -> calls.add("claim")
                "dispatch", "dispatch_revoked" -> {
                    val frame = JSONObject(payload)
                    val c = frame.getJSONObject("command")
                    val name = c.getString("command")
                    calls.add(name)
                    val e = JSONArray()
                    when (name) {
                        "edit_composition" -> e.put(state(candidate("0", "zang", 4)))
                        "query_native_candidates" -> {
                            assertEquals(revision.toString(), c.getString("revision"))
                            revision++
                            e.put(state(candidate("5", "脏", 4)))
                        }
                        "text_candidates" -> {
                            assertEquals("zhang", c.getJSONObject("request").getString("raw"))
                            val reply = JSONObject(scope.toString()).put("status", JSONObject.NULL)
                                .put("candidates", JSONArray().put(candidate("99", "张", 5)))
                            e.put(JSONObject().put("event", "text_candidates").put("reply", reply))
                            e.put(state(candidate("5", "脏", 4)))
                        }
                        "plan_host_candidates" -> e.put(JSONObject().put("event", "pro_planned").put("ticket", "8")
                            .put("host_tail_allowed", !deny).put("queries", JSONArray().put("zang")))
                        "publish_pro" -> {
                            assertEquals("张", c.getJSONArray("results").getJSONArray(0).getString(0))
                            revision++
                            e.put(state(candidate("42", "张", 4)))
                        }
                        "lock_and_commit" -> {
                            assertEquals("42", c.getString("candidate"))
                            assertEquals("6", c.getString("revision"))
                        }
                        "ack_host_write" -> {
                            e.put(JSONObject().put("event", "acked").put("token", token).put("outcome", "applied"))
                            done.offer(c.getString("outcome"))
                        }
                    }
                    out.put("response", JSONObject().put("request", frame.getString("request")).put("events", e).toString())
                }
            }
            return out.toString()
        }
        val port = object : ImeLivePort {
            fun snapshot() = ImeLiveSnapshot(JSONObject().put("editor", "10").put("document_revision", "1")
                .put("selection", JSONObject().put("start", 0).put("end", 0)).put("field", "normal")
                .put("verified", true).put("composing_region", false).put("document", ""), "", "")
            override fun capture(): CompletableFuture<ImeLiveSnapshot?> = CompletableFuture.completedFuture(snapshot())
            override fun legacyBackspace() = CompletableFuture.completedFuture(Unit)
            override fun execute(grant: JSONObject, claim: (ImeLiveSnapshot) -> Boolean): CompletableFuture<ImeLiveReceipt> {
                check(claim(snapshot()))
                writes.add(grant.getString("text"))
                return CompletableFuture.completedFuture(ImeLiveReceipt("applied", snapshot(), ""))
            }
        }
        val decoder = object : ImeLiveDecoder {
            @Volatile var enabled = true
            override val fullPinyinRecall = true
            fun available() = enabled && !(revoke && "publish_pro" in calls)
            override fun localTerm(raw: String) = if (pack && available() && raw == "zang") "张" else null
            override fun nativeFuzzyVariants(raw: String) = if (!pack && available() && raw == "zang") listOf("zhang") else emptyList()
            override fun decode(raw: String): CompletableFuture<List<String>> = error("legacy decode")
            override fun predict(before: String) = CompletableFuture.completedFuture(emptyList<String>())
        }
        val session = ImeLiveSession(::native, port, decoder, render = { _, rows, _ ->
            if (rows.any { it.id == (if (pack) "tail:pack" else "tail:fuzzy:zhang") }) menus.offer(rows)
            if ((!decoder.available() || (deny && "plan_host_candidates" in calls)) && rows.any { it.text == "脏" }) done.offer("refreshed")
        }, exited = {}, learning = false)
        try {
            session.start("{\"dataset\":\"11\"}")
            session.input("zang")
            val rows = menus.poll(5, TimeUnit.SECONDS) ?: error("no fuzzy menu: $calls")
            assertEquals("脏", rows.first().text)
            decoder.enabled = !disable
            session.choose(rows.single { it.text == "张" })
            assertEquals(if (disable || deny || revoke) "refreshed" else "applied", done.poll(5, TimeUnit.SECONDS))
            if (deny) {
                // The fake editor returns the same spelling for a new edit.
                // Only its newly published menu (revision 7) may offer the row again.
                session.input("zang")
                val fresh = menus.poll(5, TimeUnit.SECONDS) ?: error("missing fresh menu: $calls")
                assertEquals("7", fresh.single { it.text == "张" }.revision)
            }
        } finally { session.close().get(5, TimeUnit.SECONDS) }
        assertTrue(menus.isEmpty())
        assertEquals(if (disable || deny || revoke) emptyList() else listOf("张"), writes)
        assertEquals(if (pack) 0 else if (deny) 2 else 1, calls.count { it == "text_candidates" })
        assertEquals(if (disable) 0 else 1, calls.count { it == "plan_host_candidates" })
        assertEquals(if (disable || deny) 0 else 1, calls.count { it == "publish_pro" })
        for (op in listOf("lock_and_commit", "claim", "ack_host_write"))
            assertEquals(op, if (disable || deny || revoke) 0 else 1, calls.count { it == op })
    }
}
