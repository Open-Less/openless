package com.openless.app

import android.app.Activity
import android.graphics.Bitmap
import android.graphics.Canvas
import android.view.MotionEvent
import android.view.View
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import java.util.concurrent.CompletableFuture
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = android.app.Application::class)
class ImeHotPathGlideTest {
    @Test @org.robolectric.annotation.GraphicsMode(org.robolectric.annotation.GraphicsMode.Mode.NATIVE)
    fun qwertySwipeDrawsAndEmitsOneTraceWhileTapAndCancelStayDistinct() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c = owner.get()
            val prefs = c.getSharedPreferences("openless_ime_ui",0)
            prefs.edit().putString("ime_letter_gesture_mode","Glide").commit()
            val traces = mutableListOf<List<Pair<Float, Float>>>()
            val panel = ImeTypingPanel(c, ImePalette.resolve(false), View(c), {}, {}, { false }, {},
                preferGlide = { true }, collectLetterTrace = { true },
                onLetterTouch = { _, _, _, trace -> traces += trace; true })
            c.setContentView(panel)
            panel.renderKeyboard(ImeKeyboardLayer.LETTERS, ImeTypingLanguage.ENGLISH, ImeLetterCase.LOWER, "Enter", true)
            panel.measure(View.MeasureSpec.makeMeasureSpec(700,View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(400,View.MeasureSpec.EXACTLY))
            panel.layout(0,0,700,400)
            val start = panel.findViewWithTag<View>("ime-key-letters_r1_c2")
            val end = panel.findViewWithTag<View>("ime-key-letters_r1_c7")
            val grid = start.parent as View
            var down = android.os.SystemClock.uptimeMillis()
            fun send(action: Int, view: View) {
                MotionEvent.obtain(down, android.os.SystemClock.uptimeMillis(), action,
                    (view.left+view.right)/2f, (view.top+view.bottom)/2f, 0).also {
                    grid.dispatchTouchEvent(it); it.recycle()
                }
            }
            send(MotionEvent.ACTION_DOWN,start); send(MotionEvent.ACTION_UP,start)
            assertEquals(listOf(emptyList<Pair<Float,Float>>()), traces)
            // Interrupt the language recognizer without UP/CANCEL. A new stream
            // must start on its own key instead of being stolen by the picker.
            send(MotionEvent.ACTION_DOWN, panel.findViewWithTag<View>("ime-key-language"))
            send(MotionEvent.ACTION_DOWN, start); send(MotionEvent.ACTION_UP, start)
            assertEquals(2, traces.size)
            traces.removeAt(1)
            down = android.os.SystemClock.uptimeMillis()
            send(MotionEvent.ACTION_DOWN,start); send(MotionEvent.ACTION_MOVE,end)
            assertTrue(panel.findViewWithTag<View>("ime-key-popup")?.visibility != View.VISIBLE)
            val bitmap = Bitmap.createBitmap(grid.width, grid.height, Bitmap.Config.ARGB_8888)
            grid.draw(Canvas(bitmap))
            val x=(start.left+start.right+end.left+end.right)/4
            val y=(start.top+start.bottom)/2
            val trailPixel = bitmap.getPixel(x,y)
            send(MotionEvent.ACTION_CANCEL,end)
            bitmap.eraseColor(0); grid.draw(Canvas(bitmap))
            assertNotEquals(trailPixel,bitmap.getPixel(x,y))
            bitmap.recycle()
            assertEquals(1,traces.size)
            down = android.os.SystemClock.uptimeMillis()
            val space = panel.findViewWithTag<View>("ime-key-space")
            send(MotionEvent.ACTION_DOWN,start); send(MotionEvent.ACTION_MOVE,end); send(MotionEvent.ACTION_UP,space)
            assertEquals(2,traces.size)
            assertTrue(traces.last().first().first < traces.last().last().first)
        }
    }

    @Test fun closeCompletesQueuedAndCoalescedDecoderFuturesWithoutRunningTheQueue() {
        val queue = LinkedBlockingQueue<Runnable>()
        val decoder = ImeLiveRimeDecoder(RuntimeEnvironment.getApplication(), executor = { queue.add(it) })
        val superseded = decoder.decode("ni")
        val queued = decoder.decodeGlide("nihao")
        val prediction = decoder.predict("之前")
        assertTrue(superseded.isDone)
        assertFalse(queued.isDone)
        assertFalse(prediction.isDone)
        decoder.close()
        for (future in listOf(superseded, queued, prediction, decoder.decodePrefix("ni"))) {
            assertEquals(emptyList<String>(), future.get(1, TimeUnit.SECONDS))
        }
        while (true) (queue.poll() ?: break).run()
    }

    @Test fun decoderExecutorRejectionCompletesDecodeAndPrediction() {
        val decoder = ImeLiveRimeDecoder(RuntimeEnvironment.getApplication(),
            executor = { throw java.util.concurrent.RejectedExecutionException() })
        assertEquals(emptyList<String>(), decoder.decode("ni").get(1, TimeUnit.SECONDS))
        assertEquals(emptyList<String>(), decoder.predict("之前").get(1, TimeUnit.SECONDS))
        decoder.close()
    }

    @Test fun numericDragCannotCommitTheOriginalDigitEvenAfterReturningToIt() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c = owner.get()
            val actions = mutableListOf<ImeKeyAction>()
            val panel = ImeTypingPanel(c, ImePalette.resolve(false), View(c), { actions += it }, {}, { false }, {})
            c.setContentView(panel)
            panel.renderKeyboard(ImeKeyboardLayer.NUMBERS, ImeTypingLanguage.ENGLISH, ImeLetterCase.LOWER, "Enter", true)
            panel.measure(View.MeasureSpec.makeMeasureSpec(700, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(400, View.MeasureSpec.EXACTLY))
            panel.layout(0, 0, 700, 400)
            val one = panel.findViewWithTag<View>("ime-key-number_1")
            val two = panel.findViewWithTag<View>("ime-key-number_2")
            val grid = one.parent as View
            fun send(action: Int, key: View) {
                MotionEvent.obtain(0, 0, action, (key.left + key.right) / 2f, (key.top + key.bottom) / 2f, 0).also {
                    grid.dispatchTouchEvent(it); it.recycle()
                }
            }
            send(MotionEvent.ACTION_DOWN, one); send(MotionEvent.ACTION_UP, two)
            send(MotionEvent.ACTION_DOWN, one); send(MotionEvent.ACTION_MOVE, two); send(MotionEvent.ACTION_UP, one)
            assertTrue(actions.isEmpty())
            send(MotionEvent.ACTION_DOWN, one); send(MotionEvent.ACTION_UP, one)
            assertEquals(listOf(ImeKeyAction.Text("1")), actions)
        }
    }

    @Test fun privateMenuContinuesByAbsoluteOffsetBeyondFirstScreenAndSixteenSingles() {
        var revision = 0
        var selects = 0
        val labels = List(213) { ('一' + it).toString() }
        val decoder = ImeLiveRimeDecoder(RuntimeEnvironment.getApplication(), initialize = {}, generation = { 1L },
            request = { op, _, arg -> when (op) {
                "create_exact" -> JSONObject().put("session", "s")
                "set_spelling" -> JSONObject().put("revision", ++revision)
                "candidates" -> {
                    val offset = if (arg.isEmpty()) 0 else arg.substringBefore('@').toInt()
                    if (offset > 0) assertEquals("$offset@$revision", arg)
                    val rows = labels.drop(offset).take(if (offset == 0) 64 else 32)
                    JSONObject().put("revision", revision).put("candidateOffset", offset)
                        .put("candidateHasNext", offset + rows.size < labels.size).put("candidates", JSONArray(rows))
                }
                "select_absolute" -> {
                    selects++
                    assertEquals(revision.toString(), arg.substringAfter('@'))
                    JSONObject().put("commit", labels[arg.substringBefore('@').toInt()]).put("input", "")
                }
                "destroy" -> JSONObject()
                else -> error(op)
            } })
        try {
            // First screen verifies only the visible strip (12 rows = 12 selections,
            // not 64); every remaining single is reachable by absolute-offset paging.
            val all = decoder.decode("wo").get(3, TimeUnit.SECONDS).toMutableList()
            assertEquals(ImeLiveRimeDecoder.FIRST_SCREEN_CANDIDATES, all.size)
            assertEquals(ImeLiveRimeDecoder.FIRST_SCREEN_CANDIDATES, selects)
            var next = decoder.nextOffset("wo")
            assertEquals(ImeLiveRimeDecoder.FIRST_SCREEN_CANDIDATES, next)
            while (next != null) {
                val page = decoder.decodePage("wo", next, single = true).get(3, TimeUnit.SECONDS)
                assertTrue(page.whole.size <= ImeLiveRimeDecoder.PAGE_CANDIDATES)
                all.addAll(page.whole)
                next = page.next
            }
            assertEquals(labels, all)
            assertEquals(ImeLiveRimeDecoder.PAGE_CANDIDATES,
                decoder.decodePage("wo", 0, true).get(3, TimeUnit.SECONDS).whole.size)
        } finally { decoder.close() }
    }

    @Test fun nextKeyStopsLongPinyinProbesBeforeReplacementPlanIsReady() {
        val entered = CompletableFuture<Unit>()
        val resume = CompletableFuture<Unit>()
        var probes = 0
        val decoder = ImeLiveRimeDecoder(RuntimeEnvironment.getApplication(), initialize = {},
            generation = { 1L }, request = { op, _, _ -> when (op) {
                "create_exact" -> JSONObject().put("session", "s")
                "set_spelling" -> JSONObject().put("revision", 1)
                "candidates" -> JSONObject().put("revision", 1).put("candidates", JSONArray(List(32) { "北京" }))
                "select_absolute" -> {
                    probes++
                    entered.complete(Unit)
                    resume.get(2, TimeUnit.SECONDS)
                    JSONObject().put("commit", "北京")
                }
                "destroy" -> JSONObject()
                else -> error(op)
            } })
        try {
            val stale = decoder.decode("woxiangqubeijing")
            entered.get(2, TimeUnit.SECONDS)
            decoder.supersedeSpelling()
            resume.complete(Unit)
            assertEquals(emptyList<String>(), stale.get(2, TimeUnit.SECONDS))
            assertEquals(1, probes)
        } finally { resume.complete(Unit); decoder.close() }
    }

    @Test fun longPinyinDefersRemainingSelectionsAndReusesSession() {
        val raw = "woxiangqubeijing"
        val labels = List(32) { "我想去北京" + ('一' + it) }
        var sets = 0
        var inits = 0
        var generation = 1L
        val decoder = ImeLiveRimeDecoder(RuntimeEnvironment.getApplication(), initialize = { inits++ },
            generation = { generation }, request = { op, _, arg -> when (op) {
                "create_exact" -> JSONObject().put("session", "s")
                "set_spelling" -> JSONObject().put("revision", ++sets)
                "candidates" -> {
                    val offset = arg.substringBefore('@').toIntOrNull() ?: 0
                    JSONObject().put("revision", sets).put("candidateOffset", offset)
                        .put("candidateHasNext", false).put("candidates", JSONArray(labels.drop(offset)))
                }
                "select_absolute" -> JSONObject().put("commit", labels[arg.substringBefore('@').toInt()])
                "destroy" -> JSONObject()
                else -> error(op)
            } })
        try {
            val first = decoder.decode(raw).get(3, TimeUnit.SECONDS)
            assertEquals(8, sets)
            val next = checkNotNull(decoder.nextOffset(raw))
            assertEquals(8, next)
            val page = decoder.decodePage(raw, next, false).get(3, TimeUnit.SECONDS)
            assertEquals(labels, first + page.whole)
            assertEquals(null, page.next)
            assertEquals(1, inits)
            generation++
            assertEquals(labels.take(4), decoder.decodeVariant(raw).get(3, TimeUnit.SECONDS))
            assertEquals(2, inits)
        } finally { decoder.close() }
    }

    @Test fun exactPageChoiceSupersedesSameLabelPartialInEitherOrder() {
        val raw = "nihao"
        for (exact in listOf(4, 5)) {
            val decoder = ImeLiveRimeDecoder(RuntimeEnvironment.getApplication(), initialize = {}, generation = { 1L },
                request = { op, _, arg -> when (op) {
                    "create_exact" -> JSONObject().put("session", "s")
                    "set_spelling" -> JSONObject().put("revision", 1)
                    "candidates" -> JSONObject().put("revision", 1).put("preedit", "ni hao").put("candidateOffset", 4)
                        .put("candidates", JSONArray(listOf("你", "你")))
                    "select_absolute" -> if (arg.substringBefore('@').toInt() == exact) JSONObject().put("commit", "你")
                        else JSONObject().put("input", raw).put("preedit", "你hao")
                    "confirm" -> JSONObject().put("commit", "你好")
                    "destroy" -> JSONObject()
                    else -> error(op)
                } })
            try {
                val page = decoder.decodePage(raw, 4, false).get(3, TimeUnit.SECONDS)
                assertEquals(setOf("你", "你好"), page.whole.toSet())
                assertTrue(page.partial.isEmpty())
            } finally { decoder.close() }
        }
    }

    @Test fun segmentedProbePreservesNativeTailBeforePrivateConfirmation() {
        val raw = "woxiangqubeijing"
        val decoder = ImeLiveRimeDecoder(RuntimeEnvironment.getApplication(), initialize = {}, generation = { 1L },
            request = { op, _, _ -> when (op) {
                "create_exact" -> JSONObject().put("session", "s")
                "set_spelling" -> JSONObject().put("revision", 1)
                "candidates" -> JSONObject().put("revision", 1).put("preedit", "wo xiang qu bei jing")
                    .put("candidates", JSONArray(listOf("我想")))
                "select_absolute" -> JSONObject().put("input", raw).put("preedit", "我想qu bei jing")
                "confirm" -> JSONObject().put("input", "").put("commit", "我想去北京")
                "destroy" -> JSONObject()
                else -> error(op)
            } })
        try {
            assertEquals(listOf("我想去北京"), decoder.decode(raw).get(3, TimeUnit.SECONDS))
            assertTrue(decoder.wholeChoices(raw, listOf("我想去北京")).isEmpty())
            assertTrue(decoder.decodeCorrection("woxiangqubeijin").get(3, TimeUnit.SECONDS).isEmpty())
            decoder.decodeVariant("woxiangqubeijin").get(3, TimeUnit.SECONDS)
            assertEquals(mapOf("我想" to "qubeijing"), decoder.partialChoices(raw))
            assertTrue(decoder.partialChoices("other").isEmpty())
            assertEquals("wo xiang qu bei jing", decoder.formattedSpelling(raw))
        } finally { decoder.close() }
    }

    @Test fun translationTrailingPeriodKeepsWholeRowAndSegmentPartial() {
        // Decoder level, along the segmented probe above: the private engine
        // strips a trailing '.' before set_spelling (suffix="."), re-attaches
        // it to the whole commit, and records the segment partial with the
        // period kept on its tail. The without-period query keeps the plain tail.
        val raw = "woxiangqubeijing"
        val decoder = ImeLiveRimeDecoder(RuntimeEnvironment.getApplication(), initialize = {}, generation = { 1L },
            request = { op, _, arg -> when (op) {
                "create_exact" -> JSONObject().put("session", "s")
                "set_spelling" -> JSONObject().put("revision", 1)
                "candidates" -> JSONObject().put("revision", 1).put("preedit", "wo xiang qu bei jing")
                    .put("candidates", JSONArray(listOf("我想")))
                "select_absolute" -> JSONObject().put("input", raw).put("preedit", "我想qu bei jing")
                "confirm" -> JSONObject().put("input", "").put("commit", "我想去北京")
                "destroy" -> JSONObject()
                else -> error(op)
            } })
        try {
            assertEquals(listOf("我想去北京."), decoder.decode("$raw.").get(3, TimeUnit.SECONDS))
            assertEquals(mapOf("我想" to "qubeijing."), decoder.partialChoices("$raw."))
            assertEquals(listOf("我想去北京"), decoder.decode(raw).get(3, TimeUnit.SECONDS))
            assertEquals(mapOf("我想" to "qubeijing"), decoder.partialChoices(raw))
        } finally { decoder.close() }
    }

    @Test fun exactProbesComposeOncePerRowAndReadTheMenuOnlyOnce() {
        var menuReads = 0
        var sets = 0
        val decoder = ImeLiveRimeDecoder(RuntimeEnvironment.getApplication(), initialize = {}, generation = { 1L },
            request = { op, _, arg -> when (op) {
                "create_exact" -> JSONObject().put("session", "p")
                "set_spelling" -> { assertEquals("nihao",arg); JSONObject().put("revision", ++sets) }
                "candidates" -> { menuReads++; JSONObject().put("revision",sets).put("candidates",JSONArray(listOf("你好", "拟好"))) }
                "select_absolute" -> JSONObject().put("input", "").put("commit", if (arg == "0@1") "你好" else if(arg == "1@2") "拟好" else error(arg))
                else -> error("Unexpected request: $op")
            } })
        try {
            assertTrue(decoder.wholeChoices("nihao", listOf("未知候选")).isEmpty())
            assertEquals(listOf("你好", "拟好"),decoder.decode("nihao").get(3,TimeUnit.SECONDS))
            assertEquals(setOf("你好", "拟好"), decoder.wholeChoices("nihao", emptyList()))
            assertEquals(2,sets)
            assertEquals(1,menuReads)
        } finally { decoder.close() }
    }

    @Test fun candidatePageFailureReleasesTheSameTicketForRetry() {
        val views = LinkedBlockingQueue<List<ImeLiveRow>>()
        val retried = LinkedBlockingQueue<Boolean>()
        val pages = java.util.concurrent.atomic.AtomicInteger()
        val snapshot = ImeLiveSnapshot(JSONObject().put("document_revision", "1").put("selection", JSONObject()), "", "")
        val port = object : ImeLivePort {
            override fun capture() = CompletableFuture.completedFuture<ImeLiveSnapshot?>(snapshot)
            override fun execute(grant: JSONObject, claim: (ImeLiveSnapshot) -> Boolean) = error("Unexpected edit")
            override fun legacyBackspace() = error("Unexpected edit")
        }
        fun row(i: Int) = JSONObject().put("id", i.toString()).put("text", "候选$i")
        val state = JSONObject().put("event", "state").put("scope", JSONObject()).put("snapshot", JSONObject()
            .put("revision", "2").put("raw", JSONObject().put("text", "n")).put("preferred", "0")
            .put("candidates", JSONArray((1..7).map(::row))))
        val model = ImeLiveSession({ op, _, payload ->
            val response = JSONObject().put("ok", true)
            if (op == "dispatch") {
                val command = JSONObject(payload).getJSONObject("command").getString("command")
                val event = when (command) {
                    "plan_host_candidates" -> JSONObject().put("event", "pro_planned").put("queries", JSONArray()).put("ticket", "1")
                    "edit_composition" -> JSONObject(state.toString()).apply {
                        getJSONObject("snapshot").put("candidates", JSONArray())
                    }
                    "publish_pro" -> state
                    "candidate_page" -> when (pages.incrementAndGet()) {
                        1 -> JSONObject().put("event", "rejected")
                        2 -> error("temporary native failure")
                        else -> JSONObject().put("event", "candidate_page").put("revision", "2")
                            .put("page", 1).put("pages", 2).put("candidates", JSONArray(listOf(row(7))))
                    }
                    else -> null
                }
                response.put("response", JSONObject().put("events", JSONArray(listOfNotNull(event))).toString())
            }
            response.toString()
        }, port, object : ImeLiveDecoder {
            override fun decode(raw: String) = CompletableFuture.completedFuture(emptyList<String>())
        }, { _, rows, _ -> if (rows.any { it.id == "1" }) views.offer(rows) }, {})
        try {
            model.input("n")
            val first = requireNotNull(views.poll(3, TimeUnit.SECONDS))
            val load = checkNotNull(model.retryablePageLoader("2"))
            repeat(2) {
                load { retried.offer(true) }
                assertEquals(true, retried.poll(3, TimeUnit.SECONDS))
            }
            load { retried.offer(true) }
            val appended = requireNotNull(views.poll(3, TimeUnit.SECONDS))
            assertEquals(first + ImeLiveRow("7", "候选7", "2"), appended)
            assertEquals(3, pages.get())
            assertNull(model.retryablePageLoader("2"))
        } finally { model.close().get(3, TimeUnit.SECONDS) }
    }

    @Test fun pinyinKeepsSegmentedDraftAndMenuUntilNextDecode() = checkPendingSpelling(true)
    @Test fun continuedSpellingWithoutFullRecallAlsoWaitsForDecode() = checkPendingSpelling(false)

    private fun checkPendingSpelling(fullRecall: Boolean) {
        val snapshot = ImeLiveSnapshot(JSONObject().put("document_revision", "1").put("selection", JSONObject()), "", "")
        val port = object : ImeLivePort {
            override fun capture() = error("No editor IPC")
            override fun captureDraft() = CompletableFuture.completedFuture<ImeLiveSnapshot?>(snapshot)
            override fun execute(grant: JSONObject, claim: (ImeLiveSnapshot) -> Boolean) = error("No write")
            override fun legacyBackspace() = error("No delete")
        }
        var draft = ""
        val frames = LinkedBlockingQueue<Pair<String, List<String>>>()
        val started = CompletableFuture<Unit>()
        val pending = CompletableFuture<List<String>>()
        lateinit var model: ImeLiveSession
        model = ImeLiveSession({ op, _, payload ->
            val reply = JSONObject().put("ok", true)
            if (op == "dispatch") {
                val cmd = JSONObject(payload).getJSONObject("command")
                val name = cmd.getString("command")
                if (name == "edit_composition") draft += cmd.getString("text")
                val candidates = JSONArray()
                if (name == "publish_pro") candidates.put(JSONObject().put("id", "1")
                    .put("text", cmd.getJSONArray("results").getJSONArray(0).getString(0)))
                val event = if (name == "plan_host_candidates") JSONObject().put("event", "pro_planned")
                    .put("queries", JSONArray().put(draft)).put("ticket", "1")
                else JSONObject().put("event", "state").put("scope", JSONObject()).put("snapshot", JSONObject()
                    .put("revision", draft.length.toString()).put("raw", JSONObject().put("text", draft))
                    .put("preferred", "1").put("candidates", candidates))
                reply.put("response", JSONObject().put("events", JSONArray().put(event)).toString())
            }
            reply.toString()
        }, port, object : ImeLiveDecoder {
            override val fullPinyinRecall = fullRecall
            override fun formattedSpelling(draft: String) = when {
                draft == "nihao" && !started.isDone -> "ni hao"
                draft == "nihaom" && pending.isDone -> "ni hao m"
                else -> null
            }
            override fun decode(raw: String): CompletableFuture<List<String>> = when (raw) {
                "nihao" -> CompletableFuture.completedFuture(listOf("你好"))
                "nihaom" -> pending.also { started.complete(Unit) }
                else -> CompletableFuture.completedFuture(emptyList())
            }
        }, { raw, rows, _ ->
            frames.offer(ImePinyinDisplay.from(raw, model.presentedSpelling).text to rows.map { it.text })
        }, {})
        try {
            model.input("nihao")
            val first = requireNotNull(frames.poll(3, TimeUnit.SECONDS)).let {
                if (!fullRecall && "你好" !in it.second) requireNotNull(frames.poll(3, TimeUnit.SECONDS)) else it
            }
            assertEquals("ni'hao", first.first)
            assertTrue("你好" in first.second)
            model.input("m")
            started.get(3, TimeUnit.SECONDS)
            assertTrue(frames.isEmpty()) // no raw-only frame to replace the segmented preedit
            model.repaint()
            assertEquals(first, frames.poll())
            pending.complete(listOf("你好吗"))
            val next = frames.poll(3, TimeUnit.SECONDS)!!
            assertEquals("ni'hao'm", next.first)
            assertTrue("你好吗" in next.second)
        } finally { pending.complete(emptyList()); model.close().get(3, TimeUnit.SECONDS) }
    }

    @Test fun longDocumentBurstKeepsAllLettersButOnlyPlansTheLatestSpelling() {
        val source = "zhongguorenmin".repeat(2) + "shijieheping"
        val snapshot = ImeLiveSnapshot(JSONObject().put("document_revision", "1")
            .put("document", "长".repeat(4096)).put("selection", JSONObject()), "长".repeat(64), "")
        val first = CompletableFuture<ImeLiveSnapshot?>()
        val started = CompletableFuture<Unit>()
        val edits = LinkedBlockingQueue<String>()
        val decoded = LinkedBlockingQueue<String>()
        val published = CompletableFuture<Unit>()
        var captures = 0
        val port = object : ImeLivePort {
            override fun capture() = error("Unexpected editor IPC")
            override fun captureDraft(): CompletableFuture<ImeLiveSnapshot?> {
                if (++captures == 1) { started.complete(Unit); return first }
                return CompletableFuture.completedFuture(snapshot)
            }
            override fun execute(grant: JSONObject, claim: (ImeLiveSnapshot) -> Boolean) = error("Unexpected write")
            override fun legacyBackspace() = error("Unexpected delete")
        }
        var draft = ""
        val model = ImeLiveSession({ op, _, payload ->
            val response = JSONObject().put("ok", true)
            if (op == "dispatch") {
                val cmd = JSONObject(payload).getJSONObject("command")
                val name = cmd.getString("command")
                if (name == "publish_pro") published.complete(Unit)
                if (name == "edit_composition") {
                    draft += cmd.getString("text")
                    edits.offer(draft)
                }
                val event = if (name == "plan_host_candidates") JSONObject().put("event", "pro_planned")
                    .put("queries", JSONArray().put(draft)).put("ticket", "1")
                else JSONObject().put("event", "state").put("scope", JSONObject()).put("snapshot", JSONObject()
                    .put("revision", "2").put("raw", JSONObject().put("text", draft))
                    .put("preferred", "0").put("candidates", JSONArray()))
                response.put("response", JSONObject().put("events", JSONArray().put(event)).toString())
            }
            response.toString()
        }, port, object : ImeLiveDecoder {
            override fun decode(raw: String): CompletableFuture<List<String>> {
                decoded.offer(raw)
                return CompletableFuture.completedFuture(emptyList())
            }
        }, { _, _, _ -> }, {})
        try {
            model.input(source.take(1))
            started.get(2, TimeUnit.SECONDS)
            source.drop(1).forEach { model.input(it.toString()) }
            first.complete(snapshot)
            assertEquals(source, decoded.poll(2, TimeUnit.SECONDS))
            assertEquals(listOf(source.take(1), source), edits.toList())
            published.get(2, TimeUnit.SECONDS)
            assertEquals(2, captures) // one per edit; publication reuses the already-published snapshot
            assertEquals(0, decoded.size)
        } finally { first.complete(snapshot); model.close().get(3, TimeUnit.SECONDS) }
    }

    @Test fun aSlowChineseGlideDoesNotHoldTheActorOrOverwriteTheFollowingTap() {
        val glideStarted = LinkedBlockingQueue<Boolean>()
        val pendingGlide = CompletableFuture<List<String>>()
        val edited = LinkedBlockingQueue<String>()
        val frames = LinkedBlockingQueue<Pair<String,List<ImeLiveRow>>>()
        val snapshot = ImeLiveSnapshot(JSONObject().put("document_revision","1").put("selection",JSONObject()), "", "")
        val port = object : ImeLivePort {
            override fun capture() = error("Local edits and candidate publication must not perform a fresh editor IPC")
            override fun captureDraft() = CompletableFuture.completedFuture<ImeLiveSnapshot?>(snapshot)
            override fun execute(grant: JSONObject, claim: (ImeLiveSnapshot) -> Boolean) = error("No editor write expected")
            override fun legacyBackspace() = error("No editor write expected")
        }
        var draft = ""
        fun state() = JSONObject().put("event","state").put("scope",JSONObject()).put("snapshot",JSONObject()
            .put("revision","2").put("raw", JSONObject().put("text",draft)).put("preferred","0").put("candidates",JSONArray()))
        val model = ImeLiveSession({ op, _, payload ->
            val response = JSONObject().put("ok",true)
            if (op == "dispatch") {
                val command = JSONObject(payload).getJSONObject("command")
                val events = when (command.getString("command")) {
                    "native_glide_decode" -> listOf(JSONObject().put("event","glide_decoded").put("result",JSONObject()
                        .put("candidates",JSONArray().put(JSONObject().put("word","nihao")))))
                    "edit_composition" -> { draft += command.getString("text"); edited.offer(draft); listOf(state()) }
                    "plan_host_candidates" -> listOf(JSONObject().put("event","pro_planned").put("queries",JSONArray()).put("ticket","1"))
                    else -> listOf(state())
                }
                response.put("response",JSONObject().put("events",JSONArray(events)).toString())
            }
            response.toString()
        }, port, object : ImeLiveDecoder {
            override fun decode(raw: String): CompletableFuture<List<String>> {
                assertEquals("nihao",raw); glideStarted.offer(true); return pendingGlide
            }
        }, { draftText, rows, _ -> frames.offer(draftText to rows) }, {})
        try {
            model.glide(listOf(.2f to .5f,.8f to .5f))
            assertEquals(true,glideStarted.poll(2,TimeUnit.SECONDS))
            model.input("n")
            assertEquals("n",edited.poll(2,TimeUnit.SECONDS))
            pendingGlide.complete(listOf("你好"))
            model.input("i")
            assertEquals("ni",edited.poll(2,TimeUnit.SECONDS))
            while (true) {
                val frame = requireNotNull(frames.poll(2,TimeUnit.SECONDS))
                assertFalse(frame.second.any { it.id == "glide" })
                if (frame.first == "ni") break
            }
        } finally { model.close().get(3,TimeUnit.SECONDS) }
    }
}
