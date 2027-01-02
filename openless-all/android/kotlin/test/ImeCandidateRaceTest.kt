package com.openless.app

import android.content.Context
import android.os.Looper
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import android.widget.FrameLayout
import android.widget.TextView
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.LooperMode
import java.time.Duration
import java.util.concurrent.CompletableFuture
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [28])
@LooperMode(LooperMode.Mode.PAUSED)
class ImeCandidateRaceTest {
    private val context: Context get() = RuntimeEnvironment.getApplication()
    private class Engine {
        var generation = 0L
        var raw = ""
        var revision = 0L
        var reuseSessionIds = false
        val selections = mutableListOf<String>()
        var deletions = 0
        fun request(op: String, session: String, argument: String): JSONObject {
            when (op) {
                "create" -> { raw = ""; return JSONObject().put("session", if (reuseSessionIds) "reused" else "s$generation") }
                "key" -> { raw += argument.toInt().toChar(); revision++ }
                "destroy", "clear" -> { raw = ""; revision++ }
                "delete_candidate" -> { deletions++; check(argument.substringAfter('@').toLong() == revision) }
                "select_absolute" -> {
                    selections += argument
                    check(argument.substringAfter('@').toLong() == revision) { "stale_candidate" }
                    raw = ""; revision++
                }
            }
            return JSONObject().put("input", raw).put("preedit", raw).put("revision", revision)
                .put("candidates", JSONArray(if (raw.isEmpty()) emptyList() else listOf("词:$raw")))
        }
    }
    private fun drain() {
        RimeTaskQueue.executor.submit {}.get(5, TimeUnit.SECONDS)
        shadowOf(Looper.getMainLooper()).idle()
    }
    private fun controller(engine: Engine) = RimePinyinController(context,
        request = engine::request, initialize = {}, ready = { true }, engineGeneration = { engine.generation })

    @Test fun compatibilityMenuUsesPrivateProbesAndRequeriesWithoutEditorDelete() {
        var raw = ""
        var probe = ""
        var revision = 0
        val external = mutableListOf<String>()
        val model = RimePinyinController(context, request = { op, session, argument ->
            val state = JSONObject()
            when {
                op == "create" -> state.put("session", "editor")
                op == "create_exact" -> state.put("session", "scratch")
                session == "scratch" -> when (op) {
                    "set_spelling" -> { probe = argument; state.put("revision", 42) }
                    "candidates" -> state.put("candidates", JSONArray(when (probe) {
                        "nihao" -> listOf("你好")
                        "ni" -> listOf("你", "泥")
                        else -> emptyList()
                    }))
                    "select_absolute" -> { check(argument == "0@42"); state.put("input", "").put("commit", "你好") }
                    else -> state
                }
                else -> {
                    if (op == "key") {
                        raw = if (argument == "65288") raw.dropLast(1) else raw + argument.toInt().toChar()
                        revision++
                    }
                    if (op == "external") { external += argument; raw = ""; revision++ }
                    val labels = when (raw) {
                        "nihao" -> listOf("你好", "你", "好", "泥")
                        "nihaoo" -> listOf("噢")
                        else -> emptyList()
                    }
                    state.put("input", raw).put("revision", revision).put("candidates", JSONArray(labels))
                }
            }
            state
        }, initialize = {}, ready = { true }, engineGeneration = { 0 })
        var rows = emptyList<String>()
        try {
            for (letter in "nihaoo") model.appendLetter(letter) { rows = it }
            drain()
            assertEquals("nihaoo", model.currentEncoding())
            assertEquals(listOf("你好", "噢"), rows)
            assertEquals("rime-correction", model.candidateIdentity("你好").source)
            model.backspace({ rows = it }, { fail("composition must own DEL") }); drain()
            assertEquals("nihao", model.currentEncoding()); assertEquals("你好", rows.first())
            model.filterBoundary("nihao", "ni") { rows = it }; drain()
            assertEquals(listOf("你", "泥"), rows)
            model.filterBoundary("nihao", null) { rows = it }; drain()
            assertEquals("你好", rows.first())
            model.appendLetter('o') { rows = it }; drain()
            model.selectCandidate("你好") {}; drain()
            assertEquals(listOf("8@你好"), external)
        } finally { model.shutdown(); drain() }
    }

    @Test fun duplicateTextOccurrenceMapsToItsOwnNativeIndexNotFirst() {
        // Two identical native rows "同" at offsets 0 and 64. Display order is
        // re-sorted long-to-short, but a tap must resolve by occurrence:
        // occ0 -> native 0, occ1 -> native 64 (never indexOf first match).
        val selections = mutableListOf<String>()
        val controller = RimePinyinController(context, request = { op, _, arg ->
            if (op == "select_absolute") selections += arg
            val offset = if (op == "candidates" && arg.contains('@')) arg.substringBefore('@').toInt() else 0
            val rows = if (offset == 0) listOf("同", "你好") else listOf("同")
            JSONObject().put("session", "s").put("revision", 7).put("input", "tong")
                .put("candidates", JSONArray(rows)).put("candidateOffset", offset)
                .put("candidateHasNext", offset == 0).put("commit", "")
        }, initialize = {}, ready = { true }, engineGeneration = { 3L })
        try {
            var shown = emptyList<String>()
            controller.refresh { shown = it }; drain()
            controller.nextPageLoader { shown = it }!!(); drain()
            assertEquals(2, shown.count { it == "同" })
            val id0 = controller.candidateIdentity("同", 0)
            val id1 = controller.candidateIdentity("同", 1)
            assertNotEquals(id0.presentationId, id1.presentationId)
            // Capture both handles before either tap: a tap republishes page 1
            // and would clear the page-2 native index the second tap needs.
            val select0 = controller.candidateSelectionAt("同", {}, 0)
            val select1 = controller.candidateSelectionAt("同", {}, 1)
            select0(); drain()
            select1(); drain()
            assertTrue("selections=$selections", selections.any { it.startsWith("0@") })
            assertTrue("selections=$selections", selections.any { it.startsWith("2@") })
        } finally { controller.shutdown(); drain() }
    }

    @Test fun confirmedWordPredictsAndFirstBackspaceDeletesExactlyOnce() {
        val engine = Engine()
        val controller = RimePinyinController(context, request = { op, session, argument ->
            if (op == "predict") JSONObject().put("candidates", JSONArray(listOf("世界", "朋友")))
            else engine.request(op, session, argument)
        }, initialize = {}, ready = { true }, engineGeneration = { 0 })
        var rows = emptyList<String>()
        try {
            // Prediction context requires the host's explicit learning authorization.
            controller.setLearningAllowed(true)
            controller.appendLetter('n') { rows = it }; drain()
            controller.recordCommittedText("你好")
            assertEquals("你好", controller.associationContext())
            controller.selectCandidate(rows.first()) { rows = it }; drain()
            // Prediction rows are displayed strictly long to short; equal length
            // rows keep their score order (世界 before 请问 before 朋友).
            assertEquals(listOf("很高兴认识你", "有什么事", "世界", "请问", "朋友"), rows)
            assertEquals("rime-prediction", controller.candidateIdentity("世界").source)
            var deletes = 0
            controller.backspace({ rows = it }, { deletes++ }); drain()
            assertTrue(rows.isEmpty()); assertEquals(1, deletes)
            assertEquals("", controller.associationContext())
            assertFalse(controller.hasCompositionWork())
            controller.appendLetter('h') { rows = it }; drain()
            assertEquals(listOf("词:h"), rows)
        } finally { controller.shutdown(); drain() }
    }

    @Test fun repeatReleasedWhileWorkerBlockedNeverExecutesAndCompletesExactlyOnce() {
        val engine=Engine();val controller=controller(engine)
        val gate=java.util.concurrent.CountDownLatch(1)
        val valid=java.util.concurrent.atomic.AtomicBoolean(true);val done=java.util.concurrent.atomic.AtomicInteger()
        try {
            controller.appendLetter('n') {};drain()
            RimeTaskQueue.executor.execute { gate.await(5,TimeUnit.SECONDS) }
            controller.backspace({}, {}, {valid.get()}, {done.incrementAndGet()})
            valid.set(false);gate.countDown();drain()
            assertEquals("n",engine.raw);assertEquals(1,done.get())
        } finally {gate.countDown();controller.shutdown();drain()}
    }
    @Test fun repeatAckDoesNotDependOnSupersededPresentation() {
        val engine=Engine();val controller=controller(engine)
        val gate=java.util.concurrent.CountDownLatch(1);val done=java.util.concurrent.atomic.AtomicInteger()
        try {
            controller.appendLetter('n') {};drain()
            RimeTaskQueue.executor.execute { gate.await(5,TimeUnit.SECONDS) }
            controller.backspace({}, {}, {true}, {done.incrementAndGet()})
            controller.appendLetter('i') {};gate.countDown();drain()
            assertEquals(1,done.get())
        } finally {gate.countDown();controller.shutdown();drain()}
    }
    @Test fun repeatExceptionStillCompletesExactlyOnce() {
        val engine=Engine();val done=java.util.concurrent.atomic.AtomicInteger()
        val controller=RimePinyinController(context,request={op,s,arg ->
            if(op=="key" && arg=="65288")error("injected") else engine.request(op,s,arg)
        },initialize={},ready={true},engineGeneration={0})
        try {
            controller.appendLetter('n') {};drain()
            controller.backspace({}, {}, {true}, {done.incrementAndGet()});drain()
            assertEquals(1,done.get());assertEquals("n",engine.raw)
        } finally {controller.shutdown();drain()}
    }
    @Test fun maintenanceBetweenKeysRestoresWorkerSpellingEvenWhenUiHasNotPublished() {
        val engine = Engine(); val controller = controller(engine)
        val publications = mutableListOf<List<String>>()
        try {
            for (c in "ni") controller.appendLetter(c, publications::add)
            RimeTaskQueue.executor.submit {}.get(5, TimeUnit.SECONDS) // UI is deliberately paused
            RimeTaskQueue.executor.submit { engine.generation++; engine.raw = "" }.get(5, TimeUnit.SECONDS)
            for (c in "hao") controller.appendLetter(c, publications::add)
            drain()
            assertEquals("nihao", controller.currentEncoding())
            assertEquals(listOf(listOf("词:nihao")), publications)
        } finally { controller.shutdown(); drain() }
    }

    @Test fun rapidTypingAndRepeatedMaintenanceNeverPublishAnOldEmptyResult() {
        val engine = Engine(); val controller = controller(engine)
        var visible = emptyList<String>()
        try {
            val spelling = "nihaoshijie".repeat(12)
            for ((index, c) in spelling.withIndex()) {
                controller.appendLetter(c) { visible = it }
                if (index % 7 == 0) RimeTaskQueue.executor.submit { engine.generation++; engine.raw = "" }
            }
            drain()
            assertEquals(spelling, controller.currentEncoding())
            assertEquals(listOf("词:$spelling"), visible)
            controller.clear()
            controller.appendLetter('x') { visible = it }
            drain()
            assertEquals(listOf("词:x"), visible)
        } finally { controller.shutdown(); drain() }
    }

    @Test fun downSelectionKeepsOriginalNativeRevisionAndCannotSelectReplacement() {
        val engine = Engine(); val controller = controller(engine)
        try {
            controller.appendLetter('n') {}; drain()
            val select = controller.candidateSelection("词:n") {}
            val originalRevision = engine.revision
            controller.appendLetter('i') {}; drain()
            select(); drain()
            assertEquals(listOf("0@$originalRevision"), engine.selections)
            assertEquals("ni", controller.currentEncoding())
        } finally { controller.shutdown(); drain() }
    }

    @Test fun maintenanceCannotAliasOldSelectionEvenWhenNativeIdAndRevisionAreReused() {
        val engine = Engine().apply { reuseSessionIds = true }; val controller = controller(engine)
        try {
            controller.appendLetter('n') {}; drain()
            val select = controller.candidateSelection("词:n") {}
            RimeTaskQueue.executor.submit { engine.generation++; engine.raw = ""; engine.revision = 0 }.get(5, TimeUnit.SECONDS)
            select(); drain()
            assertTrue(engine.selections.isEmpty())
            assertEquals("n", controller.currentEncoding())
        } finally { controller.shutdown(); drain() }
    }

    @Test fun delayedForgetAfterMaintenanceCannotQueryOrDeleteThroughDestroyedSession() {
        val engine = Engine(); val controller = controller(engine)
        var deleted: Boolean? = null
        try {
            controller.appendLetter('n') {}; drain()
            val forget = controller.candidateDeletion("词:n", {}, { deleted = it })
            RimeTaskQueue.executor.submit { engine.generation++; engine.raw = "" }.get(5, TimeUnit.SECONDS)
            forget(); drain(); drain()
            assertEquals(false, deleted)
            assertEquals(0, engine.deletions)
            assertEquals("n", controller.currentEncoding())
        } finally { controller.shutdown(); drain() }
    }

    private fun layout(view: View) {
        view.measure(View.MeasureSpec.makeMeasureSpec(1080, View.MeasureSpec.EXACTLY),
            View.MeasureSpec.makeMeasureSpec(100, View.MeasureSpec.EXACTLY))
        view.layout(0, 0, 1080, 100)
    }
    @Test fun emptyLockedMenuContinuesOnlyOnExplicitTap() {
        val owner = Robolectric.buildActivity(android.app.Activity::class.java).setup()
        val strip = ImeCandidateStrip(owner.get(), ImePalette.resolve(false), false)
        owner.get().setContentView(strip)
        strip.composing = true
        strip.submit(emptyList(), "nihao", displayFrame = true)
        layout(strip); drain()
        val more = strip.findViewWithTag<View>("ime-cand-expand")
        assertFalse(more.isEnabled)
        var requests = 0
        strip.setRetryablePagination({ requests++ }, "nihao", expandedOnly = true)
        strip.submit(emptyList(), "nihao", displayFrame = true)
        layout(strip); drain()
        assertEquals(0, requests)
        assertTrue(more.isEnabled)
        assertEquals("继续加载候选", more.contentDescription)
        more.performClick(); more.performClick(); drain()
        assertEquals(1, requests)
        strip.setRetryablePagination(null, "nihao")
        assertFalse(more.isEnabled)
        more.performClick()
        assertEquals(1, requests)
        owner.close()
    }

    @Test fun shortUnscrollableNativeMenuDiscoversLateLoaderAndEmptyMenuAllowsTap() {
        Robolectric.buildActivity(android.app.Activity::class.java).setup().use { owner ->
            val strip = ImeCandidateStrip(owner.get(), ImePalette.resolve(false), false)
            owner.get().setContentView(strip)
            strip.composing = true
            val items = listOf(ImeCandidateStrip.Item("词", {}))
            strip.setRetryablePagination(null, "ci")
            strip.submit(items, "ci", composition = "ci", displayFrame = true)
            layout(strip); layout(strip); drain()
            var calls = 0
            strip.setRetryablePagination({ calls++ }, "ci")
            strip.submit(items, "ci", composition = "ci", displayFrame = true)
            drain()
            assertEquals(1, calls)
            strip.setRetryablePagination({ calls++ }, "xin")
            strip.submit(emptyList(), "xin", composition = "xin", displayFrame = true)
            layout(strip); drain()
            assertEquals(1, calls)
            val more = strip.findViewWithTag<View>("ime-cand-expand")
            assertTrue(more.isEnabled)
            more.performClick(); more.performClick(); drain()
            assertEquals(2, calls)
        }
    }

    @Test fun eightRowsContinueOnHorizontalScrollWithoutEagerDecode() {
        val owner = Robolectric.buildActivity(android.app.Activity::class.java).setup()
        try {
            val strip = ImeCandidateStrip(owner.get(), ImePalette.resolve(false), false)
            owner.get().setContentView(strip)
            strip.composing = true
            val items = List(8) { ImeCandidateStrip.Item("时间候选词第${it}项", {}) }
            var requests = 0
            strip.setRetryablePagination({ requests++ }, "shijian", expandedOnly = true)
            strip.submit(items, "shijian", composition = "shijian", displayFrame = true)
            layout(strip); layout(strip); drain()
            assertEquals(0, requests)
            val scroll = strip.findViewWithTag<ImeFractionalScrollView>("ime-candidate-horizontal-scroll")
            scroll.scrollTo(100000, 0); drain()
            assertTrue(scroll.scrollX > 0)
            assertEquals(1, requests)
            scroll.scrollBy(-1, 0); scroll.scrollBy(1, 0); drain()
            assertEquals(1, requests)
            strip.setRetryablePagination(null, "shijian")
            strip.submit(items + ImeCandidateStrip.Item("实践", {}), "shijian", composition = "shijian", displayFrame = true)
            layout(strip); layout(strip); drain()
            scroll.scrollTo(100000, 0); drain()
            assertEquals("实践", strip.findViewWithTag<TextView>("ime-cand-8").text.toString())
            assertEquals(1, requests)
        } finally { owner.close() }
    }

    @Test fun expandedEightRowsAcceptLateContinuationWithoutScrolling() {
        val owner = Robolectric.buildActivity(android.app.Activity::class.java).setup()
        try {
            val host = FrameLayout(owner.get())
            owner.get().setContentView(host)
            val strip = ImeCandidateStrip(owner.get(), ImePalette.resolve(false), false)
            host.addView(strip, 1080, 100)
            val expanded = strip.expandedView
            host.addView(expanded, 1080, 720)
            fun settle() {
                host.measure(View.MeasureSpec.makeMeasureSpec(1080, View.MeasureSpec.EXACTLY),
                    View.MeasureSpec.makeMeasureSpec(960, View.MeasureSpec.EXACTLY))
                host.layout(0, 0, 1080, 960)
                shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(64))
            }
            strip.composing = true
            val items = listOf("是", "时", "市", "事", "十", "使", "式", "试").map { ImeCandidateStrip.Item(it, {}) }
            strip.setRetryablePagination(null, "shi")
            strip.submit(items, "shi", composition = "shi", displayFrame = true)
            settle(); strip.setExpanded(true); settle(); settle()
            assertNotNull(expanded.findViewWithTag<View>("ime-cand-expanded-7"))
            var requests = 0
            strip.setRetryablePagination({ requests++ }, "shi", expandedOnly = true)
            strip.submit(items, "shi", composition = "shi", displayFrame = true)
            settle(); settle()
            assertEquals(1, requests)
            var picked = 0
            strip.setRetryablePagination(null, "shi")
            strip.submit(items + ImeCandidateStrip.Item("师", { picked++ }), "shi", composition = "shi", displayFrame = true)
            settle(); settle()
            val ninth = expanded.findViewWithTag<TextView>("ime-cand-expanded-8")
            assertEquals("师", ninth.text.toString())
            ninth.performClick()
            assertEquals(1, picked)
        } finally { owner.close() }
    }

    private enum class PairScenario { EXPAND, RAPID_SELECTION, DELAYED_PAGE, HORIZONTAL }

    @Test fun horizontalNativeScrollPastTwentyKeepsLastGrantAndTail() =
        exerciseInitialPairs(PairScenario.HORIZONTAL)

    @Test fun expandedNativeInitialPairsKeepLastPageGrantAndRequeryRemainingLetter() =
        exerciseInitialPairs(PairScenario.EXPAND)

    @Test fun rapidOldRowTapsDuringReceiptCannotConsumeFreshTail() =
        exerciseInitialPairs(PairScenario.RAPID_SELECTION)

    @Test fun delayedNativePageCannotAppendAfterNewLettersAreAdmitted() =
        exerciseInitialPairs(PairScenario.DELAYED_PAGE)

    private fun exerciseInitialPairs(scenario: PairScenario) {
        for ((raw, single) in listOf("nh" to "你", "wj" to "我", "zg" to "在")) {
            val pageStarted = CompletableFuture<Unit>()
            val releasePage = CompletableFuture<Unit>()
            val receipt = CompletableFuture<Unit>()
            val locks = LinkedBlockingQueue<String>()
            val editor = ImeLiveSessionTest.FakeEditor()
            val frames = LinkedBlockingQueue<Pair<String, List<ImeLiveRow>>>()
            val token = JSONObject().put("id", "1")
            val tail = JSONObject().put("id", "201").put("text", "余").put("consume_end", 1)
            val candidates = List(22) { i ->
                JSONObject().put("id", (101 + i).toString())
                    .put("text", if (i == 21) single else "词${'一' + i}")
                    .put("consume_end", if (i == 21) 1 else 2)
            }
            var draft = ""
            var grant: JSONObject? = null
            fun native(op: String, handle: String, payload: String): String {
                val reply = JSONObject().put("ok", true)
                if (op == "create") reply.put("handle", "actor")
                if (op == "capabilities") reply.put("android_full_pinyin_v1", true)
                    .put("rank", JSONObject().put("native_pinyin_ready", true))
                if (op == "take") reply.put("write", grant).also { grant = null }
                if (op != "dispatch" && op != "dispatch_revoked") return reply.toString()
                val cmd = JSONObject(payload).getJSONObject("command")
                val events = JSONArray()
                fun state(rows: List<JSONObject>) {
                    val snapshot = JSONObject().put("revision", if (draft == raw) "7" else "8").put("raw", JSONObject().put("text", draft))
                        .put("preferred", "101").put("candidates", JSONArray(rows))
                    events.put(JSONObject().put("event", "state").put("scope", JSONObject()).put("snapshot", snapshot))
                }
                when (cmd.getString("command")) {
                    "refresh_context" -> { draft = cmd.getString("composition"); state(emptyList()) }
                    "edit_composition" -> { draft += cmd.getString("text"); state(emptyList()) }
                    "query_native_candidates" -> state(if (draft == raw) candidates.take(20) else listOf(tail))
                    "extend_native_candidates" -> {
                        if (scenario == PairScenario.DELAYED_PAGE) {
                            pageStarted.complete(Unit)
                            releasePage.get(5, TimeUnit.SECONDS)
                        }
                        val offset = cmd.getInt("offset")
                        check(offset in 20..21 && cmd.getInt("limit") == 24)
                        events.put(JSONObject().put("event", "native_candidate_page").put("revision", "7")
                            .put("scope", cmd.getJSONObject("scope")).put("offset", offset).put("has_more", offset == 20)
                            .put("candidates", JSONArray().put(candidates[offset])))
                    }
                    "lock_and_commit" -> {
                        val id = cmd.getString("candidate")
                        locks.offer(id)
                        val picked = (candidates + tail).single { it.getString("id") == id }
                        grant = JSONObject(picked.toString()).put("kind", "commit").put("token", token)
                            .put("replace", JSONObject().put("start", editor.caret).put("end", editor.caret))
                    }
                    "ack_host_write" -> events.put(JSONObject().put("event", "acked").put("token", token)
                        .put("outcome", cmd.getString("outcome")).put("consumed", JSONObject()))
                }
                return reply.put("response", JSONObject().put("version", 1).put("request", JSONObject(payload).getString("request"))
                    .put("events", events).toString()).toString()
            }
            val model = ImeLiveSession(::native, editor, object : ImeLiveDecoder {
                override val fullPinyinRecall = true
                override fun decode(raw: String): CompletableFuture<List<String>> = error("unexpected host decode")
            }, { source, rows, _ -> if (rows.isNotEmpty()) frames.offer(source to rows) }, {}, learning = false)
            try {
                model.start("{}")
                model.input(raw)
                if (scenario == PairScenario.DELAYED_PAGE) {
                    val first = requireNotNull(frames.poll(5, TimeUnit.SECONDS))
                    assertEquals(6, first.second.size)
                    val load = requireNotNull(model.nextPageLoader())
                    load()
                    assertEquals(20, requireNotNull(frames.poll(5, TimeUnit.SECONDS)).second.size)
                    val extend = requireNotNull(model.nextPageLoader())
                    extend(); extend()
                    pageStarted.get(5, TimeUnit.SECONDS)
                    model.input("shi") // invalidate while the actor is extending the menu
                    releasePage.complete(Unit)
                    val fresh = requireNotNull(frames.poll(5, TimeUnit.SECONDS))
                    assertEquals(raw + "shi", fresh.first)
                    assertEquals(listOf("201"), fresh.second.map { it.id })
                    assertEquals("8", fresh.second.single().revision)
                    assertNull(model.retryablePageLoader("7"))
                    assertEquals(0, editor.writes)
                    continue
                }
                Robolectric.buildActivity(android.app.Activity::class.java).setup().use { owner ->
                    val strip = ImeCandidateStrip(owner.get(), ImePalette.resolve(false), false)
                    val host = FrameLayout(owner.get())
                    owner.get().setContentView(host)
                    val horizontal = scenario == PairScenario.HORIZONTAL
                    host.addView(strip, if (horizontal) 320 else 1080, 100)
                    host.addView(strip.expandedView, 1080, 1000)
                    strip.composing = true
                    val scroll = strip.findViewWithTag<ImeFractionalScrollView>("ime-candidate-horizontal-scroll")
                    var anchor = 0
                    for (count in listOf(6, 20, 21, 22)) {
                        val (source, rows) = requireNotNull(frames.poll(5, TimeUnit.SECONDS)) { "$raw missing page $count" }
                        assertEquals(raw, source)
                        assertEquals(candidates.take(count).map { it.getString("id") }, rows.map { it.id })
                        strip.setRetryablePagination(model.retryablePageLoader("7"), raw)
                        strip.submit(rows.map { row -> ImeCandidateStrip.Item(row.text, { model.choose(row) },
                            identity = ImeCandidateIdentity(row.text, "actor:${row.id}", row.id, row.revision)) },
                            composition = raw, displayFrame = true)
                        if (count == 6 && !horizontal) strip.setExpanded(true)
                        repeat(2) {
                            host.measure(View.MeasureSpec.makeMeasureSpec(1080, View.MeasureSpec.EXACTLY),
                                View.MeasureSpec.makeMeasureSpec(1100, View.MeasureSpec.EXACTLY))
                            host.layout(0, 0, 1080, 1100)
                            shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(64))
                        }
                        if (horizontal) {
                            assertEquals("$raw anchor at $count", anchor, scroll.scrollX)
                            scroll.scrollTo(100000, 0); drain()
                            assertTrue("$raw extent at $count", scroll.scrollX > anchor)
                            anchor = scroll.scrollX
                        }
                    }
                    assertNull(model.retryablePageLoader("7"))
                    val last = if (horizontal) strip.findViewWithTag<TextView>("ime-cand-21")
                        else strip.expandedView.findViewWithTag<TextView>("ime-cand-expanded-21")
                    assertEquals(single, last.text.toString())
                    if (scenario == PairScenario.RAPID_SELECTION) editor.receiptGate = receipt
                    assertTrue(last.performClick())
                    if (scenario == PairScenario.RAPID_SELECTION) {
                        assertEquals(true, editor.receiptReady.poll(5, TimeUnit.SECONDS))
                        assertTrue(last.performClick())
                        assertTrue(strip.expandedView.findViewWithTag<TextView>("ime-cand-expanded-18").performClick())
                        receipt.complete(Unit)
                    }
                    val (remaining, next) = requireNotNull(frames.poll(5, TimeUnit.SECONDS))
                    assertEquals(raw.drop(1), remaining)
                    assertEquals(listOf("201"), next.map { it.id })
                    assertEquals(single, editor.text)
                    assertEquals(1, editor.writes)
                    assertEquals(-1, model.draftCursor)
                    if (scenario == PairScenario.RAPID_SELECTION) {
                        // This valid choice is queued behind both stale taps.
                        model.choose(next.single())
                        assertEquals(true, editor.receiptReady.poll(5, TimeUnit.SECONDS))
                        assertEquals(listOf("122", "201"), locks.toList())
                        assertEquals(single + "余", editor.text)
                        assertEquals(2, editor.writes)
                    }
                }
            } finally {
                releasePage.complete(Unit)
                receipt.complete(Unit)
                model.close().get(5, TimeUnit.SECONDS)
            }
        }
    }

    @Test fun finitePageUsesRealChildrenAcrossRepeatedHorizontalAndExpansionLayouts() {
        val strip = ImeCandidateStrip(context, ImePalette.resolve(false), false)
        val items = List(12) { index -> ImeCandidateStrip.Item("shijian候选$index", {}) }
        strip.submit(items, composition = "shijian", displayFrame = true)
        layout(strip); layout(strip)
        val scroll = strip.findViewWithTag<ImeFractionalScrollView>("ime-candidate-horizontal-scroll")
        val row = scroll.getChildAt(0) as ViewGroup
        val track = (0 until row.childCount).map { row.getChildAt(it) }.filterIsInstance<FrameLayout>().single()
        assertEquals(items.size, track.childCount)
        val widths = items.indices.map { index -> strip.findViewWithTag<TextView>("ime-cand-$index").width }
        val target = strip.findViewWithTag<TextView>("ime-cand-7")
        val targetLeft = target.left
        repeat(2) {
            scroll.scrollTo((targetLeft - scroll.width / 3).coerceAtLeast(0), 0)
            layout(strip); layout(strip)
            assertSame(target, strip.findViewWithTag<View>("ime-cand-7"))
            assertEquals(targetLeft, target.left)
            assertEquals("shijian候选7", target.text.toString())
            assertTrue(target.getGlobalVisibleRect(android.graphics.Rect()))
            assertEquals(widths, items.indices.map { strip.findViewWithTag<TextView>("ime-cand-$it").width })
        }
        strip.setExpanded(true)
        val expanded = strip.expandedView
        expanded.measure(View.MeasureSpec.makeMeasureSpec(1080, View.MeasureSpec.EXACTLY),
            View.MeasureSpec.makeMeasureSpec(720, View.MeasureSpec.EXACTLY))
        expanded.layout(0, 0, 1080, 720)
        strip.setExpanded(false)
        layout(strip); layout(strip)
        assertEquals(0, scroll.scrollX)
        assertTrue(target.getGlobalVisibleRect(android.graphics.Rect()))
        assertEquals("shijian候选7", target.text.toString())
    }

    @Test fun inlineSpellingAndVirtualTrackShareOneHorizontalCoordinateSpace() {
        val strip = ImeCandidateStrip(context, ImePalette.resolve(false), false)
        val items = List(240) { ImeCandidateStrip.Item("词$it", {}) }
        val scroll = strip.findViewWithTag<android.widget.HorizontalScrollView>("ime-candidate-horizontal-scroll")
        val row = scroll.getChildAt(0) as android.view.ViewGroup
        val track = row.getChildAt(1) as android.view.ViewGroup
        for (prefix in listOf("wo xiang qu bei jing ".repeat(18), null)) {
            strip.submit(items, preedit = prefix, composition = "same")
            layout(strip); layout(strip)
            assertEquals(track.right, row.width)
            for (x in listOf(track.left + scroll.width, track.left + 2 * scroll.width, track.left, 0)) {
                scroll.scrollTo(x, 0)
                layout(strip)
                if (x < track.left) continue
                val pixel = scroll.scrollX - track.left + 4
                assertTrue("missing cell at $pixel", (0 until track.childCount).any {
                    val cell = track.getChildAt(it)
                    cell.visibility == View.VISIBLE && cell.left <= pixel && cell.right >= pixel - 8
                })
            }
        }
    }

    @Test fun virtualFlingBindsVisibleCellsBeforeTheNextLayout() {
        val strip = ImeCandidateStrip(context, ImePalette.resolve(false), false)
        strip.submit(List(360) { ImeCandidateStrip.Item("候选$it", {}) }, composition = "same")
        layout(strip); layout(strip)
        val scroll = strip.findViewWithTag<android.widget.HorizontalScrollView>("ime-candidate-horizontal-scroll")
        val track = (scroll.getChildAt(0) as android.view.ViewGroup).getChildAt(1) as android.view.ViewGroup
        for (step in listOf(1, 3, 6, 9, 4, 2, 0)) {
            scroll.scrollTo(scroll.width * step, 0)
            val center = scroll.scrollX + scroll.width / 2
            assertTrue("blank viewport at step $step", (0 until track.childCount).any {
                val child = track.getChildAt(it)
                child.visibility == View.VISIBLE && child.left <= center && child.right >= center - 8
            })
            assertFalse(scroll.isLayoutRequested)
        }
    }

    @Test fun horizontalDragKeepsExtentAndOverlappingCellsWithoutParentLayout() {
        val strip = ImeCandidateStrip(context, ImePalette.resolve(false), false)
        val items = List(96) { ImeCandidateStrip.Item("词$it", {}) }
        strip.submit(items, composition = "same")
        layout(strip); layout(strip)
        val scroll = strip.findViewWithTag<android.widget.HorizontalScrollView>("ime-candidate-horizontal-scroll")
        val track = scroll.getChildAt(0)
        val width = track.width
        val anchor = strip.findViewWithTag<TextView>("ime-cand-5")
        val left = anchor.left
        strip.uiTrace.clear()
        scroll.scrollTo(140, 0)
        assertSame(anchor, strip.findViewWithTag<View>("ime-cand-5"))
        assertEquals(left, anchor.left)
        assertTrue(strip.uiTrace.total(ImeUiTrace.Event.SET_TEXT) <= 5)
        for (x in 150..(width - scroll.width) step 57) {
            scroll.scrollTo(x, 0)
            assertEquals(x, scroll.scrollX)
            assertEquals(width, track.width)
            assertFalse(track.isLayoutRequested)
            assertFalse(scroll.isLayoutRequested)
        }
        assertEquals(0L, strip.uiTrace.total(ImeUiTrace.Event.VIEW_CREATE))
        assertEquals("词95", strip.findViewWithTag<TextView>("ime-cand-95").text.toString())
        val x = scroll.scrollX
        strip.submit(items + ImeCandidateStrip.Item("追加", {}), composition = "same")
        layout(strip)
        assertEquals(x, scroll.scrollX)
    }

    @Test fun pageArrivingUnderFingerWaitsUntilReleaseWithoutMovingAnchor() {
        Robolectric.buildActivity(android.app.Activity::class.java).setup().use { owner ->
            val strip = ImeCandidateStrip(owner.get(), ImePalette.resolve(false), false)
            owner.get().setContentView(strip)
            val rows = List(64) { index ->
                ImeCandidateStrip.Item("词$index", {}, identity = ImeCandidateIdentity("词$index", "local", "$index", index))
            }
            strip.submit(rows.take(32), composition = "typing", displayFrame = true)
            val main = shadowOf(Looper.getMainLooper())
            main.idleFor(Duration.ofMillis(64))
            val scroll = strip.findViewWithTag<android.widget.HorizontalScrollView>("ime-candidate-horizontal-scroll")
            fun touch(action: Int, x: Float) {
                MotionEvent.obtain(0, 16, action, x, strip.height / 2f, 0).let {
                    strip.dispatchTouchEvent(it); it.recycle()
                }
            }
            touch(MotionEvent.ACTION_DOWN, strip.width * .7f)
            touch(MotionEvent.ACTION_MOVE, strip.width * .3f)
            scroll.scrollTo(120, 0)
            val anchor = scroll.scrollX
            assertTrue(anchor > 0)
            val width = scroll.getChildAt(0).width
            strip.submit(rows, composition = "typing", displayFrame = true)
            main.idleFor(Duration.ofMillis(48))
            assertEquals(32, strip.measuredRowCount)
            assertEquals(width, scroll.getChildAt(0).width)
            assertEquals(anchor, scroll.scrollX)
            touch(MotionEvent.ACTION_CANCEL, strip.width * .3f)
            // Settle samples separate Choreographer frames, then schedules binding.
            repeat(6) { imePresentationFrame() }
            assertEquals(1L, strip.uiTrace.total(ImeUiTrace.Event.LEASE_APPLY))
            assertEquals(64, strip.measuredRowCount)
            assertEquals(anchor, scroll.scrollX)
        }
    }

    @Test fun partialNativeSelectionWithUnchangedRawReplacesRatherThanRevokesFrontRow() {
        val engine = Engine()
        val raw = "woxiangqubeijing"
        val labels = listOf("我想", "去", "北京")
        val spellings = listOf("wo xiang qu bei jing", "我想qu bei jing", "我想去bei jing")
        var step = 0
        val model = RimePinyinController(context, request = { op, session, arg ->
            if (op == "select_absolute") {
                check(arg == "0@${engine.revision}")
                step++; engine.revision++
                if (step == 3) engine.raw = ""
            }
            engine.request(if (op == "select_absolute") "state" else op, session, arg)
                .put("preedit", spellings.getOrNull(step).orEmpty())
                .put("candidates", JSONArray(listOfNotNull(labels.getOrNull(step))))
        }, initialize = {}, ready = { true }, engineGeneration = { 0 })
        val strip = ImeCandidateStrip(context, ImePalette.resolve(false), false)
        fun show(rows: List<String>) {
            val key = model.compositionIdentity()
            strip.setPagination(null, key)
            strip.submit(rows.map { ImeCandidateStrip.Item(it, model.candidateSelection(it, ::show), identity = model.candidateIdentity(it)) }, composition = key)
            layout(strip)
        }
        try {
            raw.forEach { model.appendLetter(it, ::show) }; drain()
            for (i in labels.indices) {
                assertEquals(raw, model.currentEncoding())
                assertEquals(spellings[i], model.currentPreedit())
                val first = strip.findViewWithTag<TextView>("ime-cand-0")
                assertTrue(first.isEnabled && first.isClickable)
                assertEquals(labels[i], first.text.toString())
                assertTrue(first.performClick()); drain()
            }
            assertTrue(model.isEmpty())
        } finally { model.shutdown(); drain() }
    }

    @Test fun abbreviatedPinyinSeparatesInitialsAndMapsSyntheticBoundaries() {
        for (raw in listOf("nh", "wj", "zg")) {
            val expected = "${raw[0]}'${raw[1]}"
            assertEquals(expected.replace('\'', ' '), nativePinyinPreedit(raw))
            for (preedit in listOf(raw, nativePinyinPreedit(raw))) {
                val display = ImePinyinDisplay.from(raw, preedit)
                assertEquals(expected, display.text)
                assertEquals(listOf(0, 1, 1, 2), (0..display.text.length).map(display::hit))
                assertEquals(listOf(0, 1, 3), (0..raw.length).map(display::caret))
            }
            val selected = ImePinyinDisplay.from("你$raw", "你$raw")
            assertEquals("你$expected", selected.text)
            assertEquals(listOf(0, 1, 2, 2, 3), (0..selected.text.length).map(selected::hit))
            assertEquals(listOf(0, 1, 2, 4), (0..3).map(selected::caret))
        }
    }

    @Test fun abbreviatedPinyinKeepsRetroflexAndManualBoundaries() {
        for (raw in listOf("zh", "ch", "sh")) {
            assertEquals(raw, nativePinyinPreedit(raw))
            assertEquals(raw, ImePinyinDisplay.from(raw, raw).text)
            val manual = "${raw[0]}'h"
            assertEquals(manual, nativePinyinPreedit(manual))
            val display = ImePinyinDisplay.from(manual, manual)
            assertEquals(manual, display.text)
            assertEquals((0..3).toList(), (0..3).map(display::hit))
            assertEquals((0..3).toList(), (0..3).map(display::caret))
        }
        for ((raw, expected) in listOf("zhchsh" to "zh'ch'sh", "nh'wj" to "n'h'w'j")) {
            val preedit = nativePinyinPreedit(raw)
            assertEquals(expected.replace('\'', ' '), preedit?.replace('\'', ' '))
            assertEquals(expected, ImePinyinDisplay.from(raw, preedit).text)
        }
        val manual = ImePinyinDisplay.from("n'h", "n h")
        assertEquals("n'h", manual.text)
        assertEquals((0..3).toList(), (0..3).map(manual::hit))
        assertEquals((0..3).toList(), (0..3).map(manual::caret))
    }

    @Test fun mixedInitialsAndFullSyllablesKeepAllDisplayBoundaries() {
        for ((raw, expected) in listOf(
            "nhao" to "n'hao", "nhshi" to "n'h'shi", "nihsj" to "ni'h's'j",
            "zhgshi" to "zh'g'shi", "shjhao" to "sh'j'hao", "xian" to "xian",
        )) {
            assertEquals(raw, expected.replace("'", ""))
            val preedit = nativePinyinPreedit(raw)
            assertEquals(expected, preedit?.replace(' ', '\''))
            for (echo in listOf(raw, preedit)) {
                val display = ImePinyinDisplay.from(raw, echo)
                assertEquals(raw, expected, display.text)
                for (cursor in 0..raw.length) assertEquals(raw, cursor, display.hit(display.caret(cursor)))
            }
        }
    }

    @Test fun omittedManualSeparatorsRemainEditableDisplayCharacters() {
        for ((raw, echo) in listOf("z'h" to "zh", "n''h" to "n h", "ni'hao" to "nihao", "你z'h" to "你zh")) {
            val display = ImePinyinDisplay.from(raw, echo)
            assertEquals(raw, display.text)
            for (cursor in 0..raw.length) {
                assertEquals(raw, cursor, display.caret(cursor))
                assertEquals(raw, cursor, display.hit(cursor))
            }
        }
    }

    @Test fun fullLengthSpellingKeepsEveryLetterAndCursorBoundary() {
        for (length in listOf(128, 129)) {
            for (raw in listOf("a".repeat(length), "n".repeat(length))) {
                val expected = raw.toList().joinToString("'")
                val preedit = nativePinyinPreedit(raw)
                assertEquals(expected, preedit?.replace(' ', '\''))
                for (echo in listOf(raw, preedit)) {
                    val display = ImePinyinDisplay.from(raw, echo)
                    assertEquals(expected, display.text)
                    assertEquals(length, display.text.count { it != '\'' })
                    for (cursor in 0..length) assertEquals(cursor, display.hit(display.caret(cursor)))
                }
            }
        }
        assertNull(nativePinyinPreedit("a".repeat(130)))
        assertEquals("a".repeat(130), ImePinyinDisplay.from("a".repeat(130), "a".repeat(130)).text)
    }

    @Test fun fullCandidatePageRetainsCountAndLastSelectionAfterResize() {
        val strip = ImeCandidateStrip(context, ImePalette.resolve(false), false)
        var chosen = -1
        val items = List(128) { index -> ImeCandidateStrip.Item("词$index", { chosen = index }) }
        strip.submit(items, composition = "full-page", displayFrame = true)
        layout(strip); layout(strip)
        val scroll = strip.findViewWithTag<ImeFractionalScrollView>("ime-candidate-horizontal-scroll")
        scroll.scrollTo(100000, 0)
        layout(strip)
        assertEquals(128, strip.measuredRowCount)
        val last = strip.findViewWithTag<TextView>("ime-cand-127")
        assertEquals("词127", last.text.toString())
        assertTrue(last.performClick())
        assertEquals(127, chosen)
        strip.submit(items.take(16), composition = "short-page", displayFrame = true)
        layout(strip); layout(strip)
        assertEquals(16, strip.measuredRowCount)
        assertEquals(0, scroll.scrollX)
        strip.submit(items, composition = "full-page-again", displayFrame = true)
        layout(strip); layout(strip)
        assertEquals(128, strip.measuredRowCount)
        scroll.scrollTo(100000, 0)
        layout(strip)
        assertEquals("词127", strip.findViewWithTag<TextView>("ime-cand-127").text.toString())
    }

    @Test fun emptyOrMismatchedPreeditPreservesLiteralTextAndCursor() {
        for (raw in listOf("nh", "wj", "zg", "hello world", "we’re here", "n'h", "你好😀")) {
            for (preedit in listOf(null, "", "   ", "other")) {
                val display = ImePinyinDisplay.from(raw, preedit)
                assertEquals(raw, display.text)
                for (cursor in 0..raw.codePointCount(0, raw.length)) {
                    val index = raw.offsetByCodePoints(0, cursor)
                    assertEquals(index, display.caret(cursor))
                    assertEquals(cursor, display.hit(index))
                }
            }
        }
    }

    @Test fun segmentedDisplayMapsRawOffsetsAndExpandedWhitespaceMovesToEnd() {
        val raw = "woxiangqubeijing"
        assertEquals("wo'xiang'qu'bei'jing", ImePinyinDisplay.from(raw, raw).text)
        assertEquals("我想qu'bei'jing", ImePinyinDisplay.from(raw, "我想qubeijing").text)
        assertEquals("我想去bei'jing", ImePinyinDisplay.from("我想去beijing", "我想去bei jing").text)
        val spelling = ImePinyinDisplay.from(raw, "我想qu bei jing")
        assertEquals("我想qu'bei'jing", spelling.text)
        assertEquals("ni'hao", ImePinyinDisplay.from("ni'hao", "ni hao").text)
        assertEquals("ni'hao", ImePinyinDisplay.from("nihao", "ni’hao").text)
        assertEquals(7, spelling.hit(2))
        assertEquals(9, spelling.hit(5))
        assertEquals(10, spelling.hit(6))
        assertEquals(raw, ImePinyinDisplay.from(raw, "我想other").text)
        assertEquals(3, ImePinyinDisplay.from("ni'hao", "ni hao").hit(3))
        var cursor = -1
        val panel = ImeTypingPanel(context, ImePalette.resolve(false), View(context), {}, {}, { false }, {},
            onPreeditCursor = { cursor = it; true })
        fun measure() {
            panel.measure(View.MeasureSpec.makeMeasureSpec(1080, View.MeasureSpec.EXACTLY),
                View.MeasureSpec.makeMeasureSpec(900, View.MeasureSpec.EXACTLY))
            panel.layout(0, 0, 1080, 900)
        }
        panel.setDraftCursor(9, false)
        panel.submitCandidates(emptyList(), raw, displayFrame = true, formatted = spelling.text)
        measure()
        val label = panel.findViewWithTag<TextView>("ime-cand-preedit")
        assertEquals(spelling.text, label.text.toString())
        assertEquals(15f * context.resources.displayMetrics.scaledDensity, label.textSize, .01f)
        assertFalse(label.includeFontPadding)
        val density = context.resources.displayMetrics.density
        assertEquals((5 * density).toInt(), label.paddingTop)
        assertEquals(label.paddingTop, label.paddingBottom)
        assertEquals(1f, label.lineSpacingMultiplier, 0f)
        assertEquals(0f, label.lineSpacingExtra, 0f)
        val pill = panel.findViewWithTag<View>("ime-preedit-pill")
        assertEquals(0, pill.minimumHeight + pill.paddingTop + pill.paddingBottom)
        assertEquals((36 * density).toInt(), pill.height)
        assertTrue(pill.height >= label.textSize + label.paddingTop + label.paddingBottom)
        assertEquals(panel.preeditHeadroom.height, pill.bottom)
        label.performClick(); measure()
        assertEquals("我想qu'bei'jing", label.text.toString())
        assertTrue(label.width >= pill.width - 2)
        for (action in listOf(MotionEvent.ACTION_DOWN, MotionEvent.ACTION_UP)) {
            MotionEvent.obtain(0, 10, action, pill.width - 8f, pill.height / 2f, 0).let {
                pill.dispatchTouchEvent(it); it.recycle()
            }
        }
        assertEquals(raw.length, cursor)
    }

    @Test fun slotsAndBackgroundsSurviveReplacementShrinkAndRegrowthAndDownIsFrozen() {
        val strip = ImeCandidateStrip(context, ImePalette.resolve(false), false)
        var chosen = ""
        fun items(label: String) = (0..15).map { index ->
            ImeCandidateStrip.Item("$label$index", { chosen = "$label$index" })
        }
        layout(strip); strip.submit(items("旧")); layout(strip)
        val first = strip.findViewWithTag<TextView>("ime-cand-0")
        val background = first.background
        MotionEvent.obtain(0, 0, MotionEvent.ACTION_DOWN, 10f, 10f, 0).let {
            first.dispatchTouchEvent(it); it.recycle()
        }
        strip.submit(items("新")); layout(strip)
        assertSame(first, strip.findViewWithTag<View>("ime-cand-0"))
        assertSame(background, first.background)
        // The DOWN froze the old candidate; once the slot is rebound to a
        // replacement the press is expired, so releasing over the new
        // occupant must not select either candidate.
        MotionEvent.obtain(0, 16, MotionEvent.ACTION_UP, 10f, 10f, 0).let {
            first.dispatchTouchEvent(it); it.recycle()
        }
        assertEquals("", chosen)
        strip.submit(emptyList()); strip.submit(items("再")); layout(strip)
        assertSame(first, strip.findViewWithTag<View>("ime-cand-0"))
        assertEquals(View.VISIBLE, first.visibility)
        assertEquals("再0", first.text.toString())
    }

    @Test fun attachedStripCoalescesToLatestFrameAndReattachesWithoutLosingCandidates() {
        val activity = Robolectric.buildActivity(android.app.Activity::class.java).setup().get()
        val host = FrameLayout(activity); activity.setContentView(host)
        val strip = ImeCandidateStrip(activity, ImePalette.resolve(false), false)
        host.addView(strip); shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(32))
        for (index in 0..100) strip.submit(listOf(ImeCandidateStrip.Item("词$index", {})))
        assertNull(strip.findViewWithTag<View>("ime-cand-0"))
        shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(32)); layout(strip)
        assertEquals("词100", strip.findViewWithTag<TextView>("ime-cand-0").text.toString())
        host.removeView(strip); host.addView(strip)
        shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(32))
        assertTrue(strip.findViewWithTag<View>("ime-cand-0").isEnabled)
        strip.submit(emptyList()); host.removeView(strip)
        strip.submit(listOf(ImeCandidateStrip.Item("保留", {})))
        host.addView(strip); shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(32)); layout(strip)
        assertEquals("保留", strip.findViewWithTag<TextView>("ime-cand-0").text.toString())
        activity.finish()
    }

    @Test fun candidateFlingPolicyClampsAndNeverExceedsRange() {
        val range = ImeCandidateFling.scrollRange(childWidth = 300, viewportWidth = 1080, padding = 0)
        assertEquals(0..0, range)
        val wide = ImeCandidateFling.scrollRange(childWidth = 5000, viewportWidth = 1080, padding = 0)
        assertEquals(3920, wide.last)
        assertEquals(0, ImeCandidateFling.clampVelocity(10, minVelocity = 50, platformMax = 8000))
        assertEquals(4000, ImeCandidateFling.clampVelocity(99000, minVelocity = 50, platformMax = 8000))
        assertEquals(-4000, ImeCandidateFling.clampVelocity(-99000, minVelocity = 50, platformMax = 8000))
        assertEquals(1200, ImeCandidateFling.clampVelocity(1200, minVelocity = 50, platformMax = 8000))
    }

    @Test fun conservativeFlingGlidesThenSettlesAtEndWithoutBlankTail() {
        val strip = ImeCandidateStrip(context, ImePalette.resolve(false), false)
        val selected = mutableListOf<String>()
        val items = List(96) { index ->
            ImeCandidateStrip.Item(
                "词$index",
                { selected += "词$index" },
                identity = ImeCandidateIdentity("词$index", "local", "$index", index),
            )
        }
        strip.submit(items, composition = "fling-end")
        layout(strip); layout(strip)
        val scroll = strip.findViewWithTag<ImeFractionalScrollView>("ime-candidate-horizontal-scroll")
        val maxScroll = (scroll.getChildAt(0).width - scroll.width).coerceAtLeast(0)
        assertTrue("maxScroll=$maxScroll", maxScroll > 0)
        // Fast leftward swipe: finger moves left, content glides rightward.
        fun touch(action: Int, at: Long, x: Float) {
            MotionEvent.obtain(at, at, action, x, strip.height / 2f, 0).let {
                try { strip.dispatchTouchEvent(it) } finally { it.recycle() }
            }
        }
        touch(MotionEvent.ACTION_DOWN, 0, 900f)
        touch(MotionEvent.ACTION_MOVE, 16, 650f)
        touch(MotionEvent.ACTION_MOVE, 32, 400f)
        val afterDrag = scroll.scrollX
        touch(MotionEvent.ACTION_UP, 48, 380f)
        assertTrue(selected.isEmpty())
        // Let the bounded fling run to rest on the paused looper clock.
        val main = shadowOf(Looper.getMainLooper())
        repeat(120) { main.idleFor(Duration.ofMillis(16)) }
        assertTrue("drag=$afterDrag settled=${scroll.scrollX}", scroll.scrollX > afterDrag)
        assertTrue(scroll.scrollX <= maxScroll)
        assertFalse(scroll.flinging)
        assertTrue(selected.isEmpty())
        repeat(10) { main.idleFor(Duration.ofMillis(32)) }
        assertTrue(scroll.scrollX in 0..maxScroll)
    }

    @Test fun touchInterruptAndNewCandidatesStopFlingWithoutSelecting() {
        val strip = ImeCandidateStrip(context, ImePalette.resolve(false), false)
        val selected = mutableListOf<String>()
        fun row(tag: String, count: Int) = List(count) { index ->
            ImeCandidateStrip.Item(
                "$tag$index",
                { selected += "$tag$index" },
                identity = ImeCandidateIdentity("$tag$index", "local", "$tag-$index", "$tag-$index"),
            )
        }
        strip.submit(row("词", 96), composition = "swing")
        layout(strip); layout(strip)
        val scroll = strip.findViewWithTag<ImeFractionalScrollView>("ime-candidate-horizontal-scroll")
        val maxScroll = (scroll.getChildAt(0).width - scroll.width).coerceAtLeast(0)
        fun touch(action: Int, at: Long, x: Float) {
            MotionEvent.obtain(at, at, action, x, strip.height / 2f, 0).let {
                try { strip.dispatchTouchEvent(it) } finally { it.recycle() }
            }
        }
        val main = shadowOf(Looper.getMainLooper())
        touch(MotionEvent.ACTION_DOWN, 0, 900f)
        touch(MotionEvent.ACTION_MOVE, 16, 600f)
        touch(MotionEvent.ACTION_MOVE, 32, 350f)
        touch(MotionEvent.ACTION_UP, 48, 330f)
        main.idleFor(Duration.ofMillis(16))
        assertTrue("expected a running fling after fast UP", scroll.flinging)
        // New composition lands mid-fling: scrollTo(0) in the frame stops it.
        strip.submit(row("新", 96), composition = "fresh")
        layout(strip)
        assertFalse(scroll.flinging)
        assertEquals(0, scroll.scrollX)
        main.idleFor(Duration.ofMillis(64))
        assertEquals(0, scroll.scrollX)
        assertEquals(0, scroll.scrollX.coerceIn(0, maxScroll))
        // Restart a fling, then interrupt with a fresh DOWN: it must stop and
        // a plain tap afterwards must select exactly the tapped candidate.
        touch(MotionEvent.ACTION_DOWN, 100, 900f)
        touch(MotionEvent.ACTION_MOVE, 116, 600f)
        touch(MotionEvent.ACTION_MOVE, 132, 350f)
        touch(MotionEvent.ACTION_UP, 148, 330f)
        main.idleFor(Duration.ofMillis(16))
        if (scroll.flinging) {
            touch(MotionEvent.ACTION_DOWN, 200, 200f)
            assertFalse(scroll.flinging)
            touch(MotionEvent.ACTION_CANCEL, 216, 200f)
        }
        assertTrue(selected.isEmpty())
        // Slow tap (no slop travel) still selects and never flings. Reset to
        // the row start first: mid-fling the pool has recycled index 0 out.
        scroll.scrollTo(0, 0); layout(strip); layout(strip)
        val first = strip.findViewWithTag<TextView>("ime-cand-0")
        assertNotNull(first)
        val cx = first.left + first.width / 2f
        val cy = first.top + first.height / 2f
        MotionEvent.obtain(300, 300, MotionEvent.ACTION_DOWN, cx, cy, 0).let { strip.dispatchTouchEvent(it); it.recycle() }
        MotionEvent.obtain(300, 316, MotionEvent.ACTION_UP, cx, cy, 0).let { strip.dispatchTouchEvent(it); it.recycle() }
        main.idle()
        assertFalse(scroll.flinging)
        assertEquals(listOf("新0"), selected)
    }

    @Test fun narrowRowNeverFlingsAndRtlKeepsPhysicalRange() {
        val strip = ImeCandidateStrip(context, ImePalette.resolve(false), false)
        strip.submit(listOf(ImeCandidateStrip.Item("唯一", {})), composition = "narrow")
        layout(strip); layout(strip)
        val scroll = strip.findViewWithTag<ImeFractionalScrollView>("ime-candidate-horizontal-scroll")
        assertEquals(View.LAYOUT_DIRECTION_LTR, scroll.layoutDirection)
        scroll.fling(3000)
        assertFalse(scroll.flinging)
        assertEquals(0, scroll.scrollX)
        // Explicit programmatic scroll still works and stops nothing else.
        scroll.scrollTo(0, 0)
        assertEquals(0, scroll.scrollX)
    }

    @Test fun identicalResubmitDoesNotRebindButClickStillUsesNewestGrant() {
        val strip = ImeCandidateStrip(context, ImePalette.resolve(false), false)
        var chosen = ""
        fun items(label: String, tag: String) = listOf(
            ImeCandidateStrip.Item(label, { chosen = tag },
                identity = ImeCandidateIdentity(label, "test", "0:$label", tag)),
            ImeCandidateStrip.Item("二", {},
                identity = ImeCandidateIdentity("二", "test", "1:二", tag)),
        )
        strip.submit(items("一", "old"), composition = "same")
        layout(strip); layout(strip)
        val first = strip.findViewWithTag<TextView>("ime-cand-0")
        assertEquals("一", first.text.toString())
        strip.uiTrace.clear()
        // Same visible frame, fresh Item objects + fresh select lambdas:
        // must not rebind (no SET_TEXT / VIEW_CREATE) — the blink fix.
        strip.submit(items("一", "new"), composition = "same")
        layout(strip)
        assertSame(first, strip.findViewWithTag<View>("ime-cand-0"))
        assertEquals(0L, strip.uiTrace.total(ImeUiTrace.Event.SET_TEXT))
        assertEquals(0L, strip.uiTrace.total(ImeUiTrace.Event.VIEW_CREATE))
        // Click still lands on the newest grant, not the stale lambda.
        assertTrue(first.performClick())
        assertEquals("new", chosen)
        // A real label change still rebinds.
        strip.uiTrace.clear()
        strip.submit(items("变", "new2"), composition = "changed")
        layout(strip)
        assertEquals("变", strip.findViewWithTag<TextView>("ime-cand-0").text.toString())
        assertTrue(strip.uiTrace.total(ImeUiTrace.Event.SET_TEXT) > 0)
    }

    @Test fun pressSlopIsPureAndStrictlyBeyond() {
        assertFalse(ImeCandidateStrip.PressSlop.beyondSlop(100f, 100f, 100f, 100f, 16))
        assertFalse(ImeCandidateStrip.PressSlop.beyondSlop(100f, 100f, 116f, 100f, 16))
        assertTrue(ImeCandidateStrip.PressSlop.beyondSlop(100f, 100f, 117f, 100f, 16))
        assertFalse(ImeCandidateStrip.PressSlop.beyondSlop(100f, 100f, 100f, 84f, 16))
        assertTrue(ImeCandidateStrip.PressSlop.beyondSlop(100f, 100f, 100f, 83f, 16))
        assertFalse(ImeCandidateStrip.PressSlop.beyondSlop(100f, 100f, 100f, 100f, 0))
        assertTrue(ImeCandidateStrip.PressSlop.beyondSlop(100f, 100f, 101f, 100f, 0))
        assertTrue(ImeCandidateStrip.PressSlop.beyondSlop(100f, 100f, 101f, 100f, -1))
    }

    @Test fun horizontalDragInsideWideCellDoesNotSelectOnRelease() {
        val strip = ImeCandidateStrip(context, ImePalette.resolve(false), false)
        val selected = mutableListOf<String>()
        // The row cell width is its natural text width (floor dp(42), density 1
        // in unit tests), so a genuinely wide cell needs a long first label;
        // the remaining cells stay short. Selection order is unchanged.
        fun row(tag: String) = List(8) { index ->
            val label = if (index == 0) "词".repeat(220) else "$tag$index"
            val chosen = if (index == 0) label else "$tag$index"
            ImeCandidateStrip.Item(
                label,
                { selected += chosen },
                identity = ImeCandidateIdentity(label, "local", "$tag-$index", "$tag-$index"),
            )
        }
        strip.submit(row("词"), composition = "wide-drag")
        layout(strip); layout(strip)
        val first = strip.findViewWithTag<TextView>("ime-cand-0")
        assertNotNull(first)
        assertTrue("cell width=${first.width}", first.width > 200)
        val y = first.height / 2f
        fun send(action: Int, at: Long, x: Float) {
            MotionEvent.obtain(0, at, action, x, y, 0).let {
                try { strip.dispatchTouchEvent(it) } finally { it.recycle() }
            }
        }
        // Long horizontal drag that stays inside the wide first cell, then
        // releases back inside it: a swipe, never a tap.
        send(MotionEvent.ACTION_DOWN, 0, 40f)
        send(MotionEvent.ACTION_MOVE, 16, 180f)
        send(MotionEvent.ACTION_MOVE, 32, 260f)
        send(MotionEvent.ACTION_UP, 48, 260f)
        shadowOf(Looper.getMainLooper()).idle()
        assertTrue(selected.toString(), selected.isEmpty())
        // A genuine tap (no slop travel) still selects exactly once. The drag
        // above scrolled the row, so use the cell's on-screen centre
        // (its layout position minus the current scroll offset).
        val hScroll = strip.findViewWithTag<android.view.View>("ime-candidate-horizontal-scroll")
        val cx = first.left - hScroll.scrollX + first.width / 2f
        val cy = first.top + first.height / 2f
        MotionEvent.obtain(100, 100, MotionEvent.ACTION_DOWN, cx, cy, 0).let {
            strip.dispatchTouchEvent(it); it.recycle()
        }
        MotionEvent.obtain(100, 116, MotionEvent.ACTION_UP, cx, cy, 0).let {
            strip.dispatchTouchEvent(it); it.recycle()
        }
        shadowOf(Looper.getMainLooper()).idle()
        assertEquals(listOf("词".repeat(220)), selected)
    }

    @Test fun secondaryPointerDuringPressExpiresTapWithoutSelecting() {
        val strip = ImeCandidateStrip(context, ImePalette.resolve(false), false)
        val selected = mutableListOf<String>()
        fun row(tag: String) = List(8) { index ->
            ImeCandidateStrip.Item(
                "$tag$index",
                { selected += "$tag$index" },
                identity = ImeCandidateIdentity("$tag$index", "local", "$tag-$index", "$tag-$index"),
            )
        }
        strip.submit(row("词"), composition = "multi")
        layout(strip); layout(strip)
        val first = strip.findViewWithTag<TextView>("ime-cand-0")
        assertNotNull(first)
        val cx = first.left + first.width / 2f
        val cy = first.top + first.height / 2f
        MotionEvent.obtain(0, 0, MotionEvent.ACTION_DOWN, cx, cy, 0).let {
            strip.dispatchTouchEvent(it); it.recycle()
        }
        // Second finger lands mid-press: the tap snapshot is expired in the
        // primary cell (HorizontalScrollView may consume POINTER_DOWN
        // itself; direct delivery exercises the same listener path).
        val props = arrayOf(
            android.view.MotionEvent.PointerProperties().apply { id = 0 },
            android.view.MotionEvent.PointerProperties().apply { id = 1 },
        )
        val coords = arrayOf(
            android.view.MotionEvent.PointerCoords().apply { x = cx; y = cy },
            android.view.MotionEvent.PointerCoords().apply { x = cx + 40f; y = cy },
        )
        val down2 = MotionEvent.ACTION_POINTER_DOWN or (1 shl MotionEvent.ACTION_POINTER_INDEX_SHIFT)
        MotionEvent.obtain(0, 8, down2, 2, props, coords, 0, 0, 1f, 1f, 0, 0, 0, 0).let {
            try { first.onTouchEvent(it) } finally { it.recycle() }
        }
        MotionEvent.obtain(0, 16, MotionEvent.ACTION_UP, cx, cy, 0).let {
            try { first.onTouchEvent(it) } finally { it.recycle() }
        }
        shadowOf(Looper.getMainLooper()).idle()
        assertTrue(selected.toString(), selected.isEmpty())
    }
}
