package com.openless.app

import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.util.Collections
import java.util.concurrent.CompletableFuture
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit

/**
 * Next-word (empty pinyin) prediction, committed-context re-ranking and the
 * latency budget of the key -> candidate path.
 *
 * The actor fixture is a deterministic JSON protocol double, so these tests also
 * pin down how many editor round trips the session performs per keystroke.
 */
class ImeNextWordPredictionTest {

    // ------------------------------------------------------------------
    // Structural next-word model (pure, no session).
    // ------------------------------------------------------------------

    @Test fun particleFollowsWordClassInsteadOfAlwaysDefaultingToDe() {
        // Bare particles still reach the native reranker dictionary...
        assertEquals("地", RimePrediction.structural("他非常认真").first().second)
        assertEquals("的", RimePrediction.structural("这个东西很漂亮").first().second)
        assertEquals("得", RimePrediction.structural("他跑").first().second)
        // ...but are filtered from the visible prediction chips as padding.
        assertEquals(emptyList<String>(), RimePrediction.next("他非常认真", emptyList(), emptyList()))
        assertEquals(emptyList<String>(), RimePrediction.next("这个东西很漂亮", emptyList(), emptyList()))
        assertEquals(emptyList<String>(), RimePrediction.next("他跑", emptyList(), emptyList()))
        // A bare character is not enough evidence for a complement particle.
        assertFalse("得" in RimePrediction.structural("跑").map { it.second })
        assertEquals(emptyList<String>(), RimePrediction.next("今天。", emptyList(), emptyList()))
    }

    @Test fun structuralLayerOffersVerbObjectAndFunctionWordTails() {
        assertTrue(RimePrediction.structural("我想吃").any { it.second == "饭" })
        assertTrue(RimePrediction.structural("我们开始").any { it.second == "工作" })
        assertTrue(RimePrediction.structural("明白了").any { it.second == "吗" })
        assertTrue(RimePrediction.structural("谢谢你").any { it.second == "们" })
        // Non-Han endings are another language's business, not Chinese prediction.
        assertEquals(emptyList<Triple<String, String, Double>>(), RimePrediction.structural("hello "))
    }

    @Test fun structuralLayerNeverOutranksCuratedOrPersonalEvidence() {
        // Curated bigram keeps its order; grammar only fills slots nothing else claimed.
        assertEquals(listOf("再说", "联系", "见"), RimePrediction.next("那就回头", emptyList(), emptyList()))
        val picks = RimePrediction.history("一起去北京") { key -> if (key == "北京") listOf("出差" to 200.0) else emptyList() }
        assertEquals(listOf("欢迎你", "出差", "旅游", "时间", "大学", "市"),
            RimePrediction.next("一起去北京", listOf("旅游", "旅游", "啊"), listOf("旅游", "旅游", "!", "啊", "欢迎你", ""), picks))
        // Nothing curated matched, and the bare grammar particle is filtered
        // from visible predictions.
        assertEquals(emptyList<String>(), RimePrediction.next("他非常认真", emptyList(), emptyList()))
    }

    @Test fun tailKeepsWholeCodePoints() {
        assertEquals("一二三四五六七八", RimePrediction.tail("前言一二三四五六七八"))
        assertEquals("𠀀一二", RimePrediction.tail("前言𠀀一二", 3))
    }

    @Test fun rerankOnlyReordersAndNeverChangesTheRowSet() {
        val page = listOf("你", "尼", "拟", "泥", "呢")
        val promoted = RimePrediction.promote(page, mapOf("泥" to 0, "拟" to 1, "呢" to 2))
        // The verified head keeps its slot; the rest follow prediction order.
        assertEquals("你", promoted.first())
        assertEquals(page.toSet(), promoted.toSet())
        assertEquals(page.size, promoted.size)
        assertEquals(listOf("泥", "拟", "呢", "尼"), promoted.drop(1))
        // Unranked rows keep their original relative order and no row disappears.
        assertEquals(page, RimePrediction.promote(page, emptyMap()))
    }

    // ------------------------------------------------------------------
    // Session integration: no editor round trip on the candidate hot path.
    // ------------------------------------------------------------------

    @Test fun keystrokePublicationReusesTheVerifiedSnapshotAndNeverRepublishesState() {
        val fixture = Fixture("上一句")
        try {
            fixture.model.input("n")
            fixture.settle()
            fixture.model.input("i")
            val rows = fixture.await { it.any { row -> row.text == "ni候选" } }
            fixture.settle()
            // The raw spelling row is never exposed as a candidate while it is typed.
            assertFalse(rows.any { row -> row.text == "ni" })
            // One draft capture per keystroke; the full editor read belongs to start().
            assertEquals(2, fixture.draftCaptures)
            assertEquals(1, fixture.fullCaptures)
            // A composition-only edit never re-sends an identical full-document state frame.
            assertEquals(1, fixture.statePushes)
        } finally {
            fixture.model.close().get(5, TimeUnit.SECONDS)
        }
    }

    @Test fun emptyDraftPredictionUsesCommittedContextAndSnowballsWithoutACapture() {
        val fixture = Fixture("", decodeWith = { listOf("你好") }, decoderPredict = { before ->
            when (before) {
                "你好" -> listOf("世界")
                "你好世界" -> listOf("真好")
                else -> emptyList()
            }
        })
        try {
            fixture.model.input("ni")
            val base = fixture.await { rows -> rows.any { row -> row.text == "你好" } }
            fixture.model.choose(base.first { it.text == "你好" })
            fixture.awaitEditor("你好")
            val predictions = fixture.await { rows -> rows.any { row -> row.id == "prediction" } }
            // Render frames are offered from inside the actor action; drain it before
            // asserting on counters and on the model calls the same action made.
            fixture.settle()
            assertTrue(predictions.any { it.text == "世界" })
            // The prediction reused the write ACK snapshot: only start() and choose() read
            // the editor, and prediction itself never captures anything.
            assertEquals(2, fixture.fullCaptures)
            assertEquals(1, fixture.draftCaptures)
            assertEquals(listOf("你好"), fixture.predicatedOn)
            // Clicking a prediction commits it and predicts again from the new text.
            fixture.model.choosePrediction(predictions.first { it.text == "世界" })
            fixture.awaitEditor("你好世界")
            val snowball = fixture.await { rows -> rows.any { row -> row.text == "真好" } }
            fixture.settle()
            assertTrue(snowball.all { it.id == "prediction" })
            assertEquals(listOf("你好", "你好世界"), fixture.predicatedOn)
            assertEquals("你好世界", fixture.contexts.last())
            assertEquals(3, fixture.fullCaptures)
            assertEquals(1, fixture.draftCaptures)
        } finally {
            fixture.model.close().get(5, TimeUnit.SECONDS)
        }
    }

    @Test fun committedContextReranksThePageOnTheDecodeLaneOnly() {
        val fixture = Fixture("我想", decodeWith = { listOf("你", "尼", "拟") })
        try {
            fixture.model.input("n")
            fixture.model.input("i")
            val rows = fixture.await { it.any { row -> row.text == "拟" } }
            fixture.settle()
            // rankContext reversed the page; the raw spelling row is never exposed.
            assertEquals(listOf("拟", "尼", "你"), rows.map { it.text })
            assertEquals("我想", fixture.rankedWith.last())
            assertEquals("我想", fixture.contexts.last())
            assertEquals(1, fixture.fullCaptures)
        } finally {
            fixture.model.close().get(5, TimeUnit.SECONDS)
        }
    }

    @Test fun sensitiveFieldNeverReceivesContextOrPrediction() {
        val fixture = Fixture("上一句", contextEnabled = false)
        try {
            fixture.model.input("ni")
            val rows = fixture.await { it.any { row -> row.text == "ni候选" } }
            fixture.settle()
            assertTrue(rows.any { it.text == "ni候选" })
            // Password / opt-out / sensitive-package session: no committed tail leaves the
            // session, no contextual re-rank runs and no next-word model is consulted.
            assertEquals(emptyList<String>(), fixture.contexts.toList())
            assertEquals(emptyList<String>(), fixture.rankedWith.toList())
            assertEquals(emptyList<String>(), fixture.predicatedOn.toList())
            assertTrue(fixture.rendered.all { frame -> frame.none { it.id == "prediction" } })
        } finally {
            fixture.model.close().get(5, TimeUnit.SECONDS)
        }
    }

    /**
     * Deterministic actor double: records every `state` push and every editor read,
     * and answers the same JSON frames the packaged native actor does.
     */
    private class Fixture(
        private var text: String,
        private val decodeWith: (String) -> List<String> = { listOf("${it}候选") },
        private val decoderPredict: (String) -> List<String> = { emptyList() },
        contextEnabled: Boolean = true,
    ) {
        private val frames = LinkedBlockingQueue<List<ImeLiveRow>>()
        private val editorTexts = LinkedBlockingQueue<String>()
        val predicatedOn = Collections.synchronizedList(mutableListOf<String>())
        val contexts = Collections.synchronizedList(mutableListOf<String>())
        val rankedWith = Collections.synchronizedList(mutableListOf<String>())
        /** Every rendered frame, so a test can prove no prediction frame ever appeared. */
        val rendered = Collections.synchronizedList(mutableListOf<List<ImeLiveRow>>())
        var statePushes = 0
        var draftCaptures = 0
        var fullCaptures = 0
        private var revision = 0
        private var draft = ""
        private var published = emptyList<Pair<String, String>>()
        private var pendingGrant = emptyGrant()

        private fun snapshot(): ImeLiveSnapshot {
            val caret = text.codePointCount(0, text.length)
            val state = JSONObject().put("document_revision", revision.toString())
                .put("selection", JSONObject().put("start", caret).put("end", caret))
                .put("document", text).put("editor", "1").put("field", "normal").put("verified", true)
            return ImeLiveSnapshot(state, text, "")
        }

        private fun emptyGrant() = JSONObject().put("kind", "commit").put("text", "").put("consume_end", 0)
            .put("token", JSONObject().put("session", "s").put("transaction", "t").put("attempt", "a"))
            .put("scope", JSONObject().put("session", "s").put("generation", "g").put("revision", "1"))

        private val port = object : ImeLivePort {
            override fun capture(): CompletableFuture<ImeLiveSnapshot?> {
                fullCaptures++
                return CompletableFuture.completedFuture(snapshot())
            }
            override fun captureDraft(): CompletableFuture<ImeLiveSnapshot?> {
                draftCaptures++
                return CompletableFuture.completedFuture(snapshot())
            }
            override fun execute(grant: JSONObject, claim: (ImeLiveSnapshot) -> Boolean) =
                CompletableFuture.completedFuture(run {
                    val before = snapshot()
                    if (!claim(before)) ImeLiveReceipt("not_applied", before, "")
                    else {
                        text += grant.optString("text")
                        revision++
                        editorTexts.offer(text)
                        ImeLiveReceipt("applied", snapshot(), "")
                    }
                })
            override fun legacyBackspace() = CompletableFuture.completedFuture(Unit)
        }

        private fun stateEvent(candidates: List<String>, preferred: String = "1") = JSONObject()
            .put("event", "state").put("scope", JSONObject())
            .put("snapshot", JSONObject().put("revision", (revision + 1).toString())
                .put("raw", JSONObject().put("text", draft)).put("preferred", preferred)
                .put("candidates", JSONArray(candidates.mapIndexed { i, value ->
                    JSONObject().put("id", (i + 1).toString()).put("text", value)
                })))

        private fun quietState() = JSONObject().put("event", "state").put("scope", JSONObject())

        private fun events(vararg values: JSONObject) = JSONObject().put("events", JSONArray(values.toList())).toString()

        val model = ImeLiveSession({ op, _, payload ->
            val reply = JSONObject().put("ok", true)
            when (op) {
                "create", "capabilities" -> reply.put("handle", "h")
                "state" -> statePushes++
                "take" -> reply.put("write", pendingGrant)
                "claim", "destroy", "revoke" -> Unit
                "dispatch" -> {
                    val command = JSONObject(payload).getJSONObject("command")
                    val name = command.getString("command")
                    val response = when (name) {
                        "plan_host_candidates" -> events(JSONObject().put("event", "pro_planned")
                            .put("queries", JSONArray().put(draft)).put("ticket", "1"))
                        "publish_pro" -> {
                            val rows = command.getJSONArray("results").getJSONArray(0)
                            published = List(rows.length()) { (it + 1).toString() to rows.getString(it) }
                            events(stateEvent(published.map { it.second }))
                        }
                        "edit_composition" -> {
                            val position = command.getInt("position")
                            val cut = (position - if (command.getInt("delete_before") > 0) 1 else 0)
                                .coerceIn(0, draft.length)
                            draft = draft.take(cut) + command.getString("text") + draft.drop(cut)
                            events(stateEvent(emptyList(), preferred = "0"))
                        }
                        // The session publishes its adopted literal text as the composition
                        // before locking it, so the actor double mirrors that here.
                        "refresh_context" -> {
                            draft = command.optString("composition")
                            events(quietState())
                        }
                        "predict_next" -> events(JSONObject().put("event", "predicted").put("candidates", JSONArray()))
                        "lock_and_commit" -> {
                            val candidate = command.getString("candidate")
                            val committed = if (candidate == "0") draft
                            else published.firstOrNull { it.first == candidate }?.second ?: draft
                            pendingGrant = emptyGrant().put("kind", "commit").put("text", committed)
                                .put("consume_end", draft.codePointCount(0, draft.length))
                            events(quietState())
                        }
                        "ack_host_write" -> events(JSONObject().put("event", "acked").put("outcome", "applied")
                            .put("token", pendingGrant.getJSONObject("token")))
                        "arm_undo_commit" -> events(JSONObject().put("event", "undo_armed"))
                        else -> events(quietState())
                    }
                    reply.put("response", response)
                }
            }
            reply.toString()
        }, port, object : ImeLiveDecoder {
            override val fullPinyinRecall = true
            override fun decode(raw: String): CompletableFuture<List<String>> =
                CompletableFuture.completedFuture(decodeWith(raw))
            override fun predict(before: String): CompletableFuture<List<String>> {
                predicatedOn.add(before)
                return CompletableFuture.completedFuture(decoderPredict(before))
            }
            override fun updateContext(context: String) { contexts.add(context) }
            override fun rankContext(context: String, rows: List<String>): List<String> {
                rankedWith.add(context)
                return rows.reversed()
            }
        }, { _, rows, _ -> frames.offer(rows); rendered.add(rows) }, {}, contextEnabled = contextEnabled,
            requireNativeFullPinyin = false) // This actor double exercises the host decoder's prediction and rank callbacks.

        init {
            model.start("{}")
            settle()
        }

        /** Drains the actor queue without waiting for a render frame. */
        fun settle() {
            val worker = ImeLiveSession::class.java.getDeclaredField("worker").apply { isAccessible = true }
                .get(model) as java.util.concurrent.ExecutorService
            worker.submit {}.get(5, TimeUnit.SECONDS)
        }

        fun await(predicate: (List<ImeLiveRow>) -> Boolean): List<ImeLiveRow> {
            val until = System.nanoTime() + TimeUnit.SECONDS.toNanos(5)
            var last: List<ImeLiveRow>? = null
            while (System.nanoTime() < until) {
                val value = frames.poll(100, TimeUnit.MILLISECONDS) ?: continue
                last = value
                if (predicate(value)) return value
            }
            error("render timeout; last=$last; text=$text; draft='$draft'")
        }

        fun awaitEditor(expected: String) {
            val until = System.nanoTime() + TimeUnit.SECONDS.toNanos(5)
            while (System.nanoTime() < until) {
                if (editorTexts.poll(100, TimeUnit.MILLISECONDS) == expected) return
                if (text == expected) return
            }
            error("editor timeout; text=$text expected=$expected")
        }
    }
}
