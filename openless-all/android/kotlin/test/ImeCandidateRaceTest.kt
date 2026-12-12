package com.openless.app

import android.content.Context
import android.os.Looper
import android.view.MotionEvent
import android.view.View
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

    @Test fun confirmedWordPredictsAndBackspaceDismissesWithoutDeletingDocument() {
        val engine = Engine()
        val controller = RimePinyinController(context, request = { op, session, argument ->
            if (op == "predict") JSONObject().put("candidates", JSONArray(listOf("世界", "朋友")))
            else engine.request(op, session, argument)
        }, initialize = {}, ready = { true }, engineGeneration = { 0 })
        var rows = emptyList<String>()
        try {
            controller.appendLetter('n') { rows = it }; drain()
            controller.recordCommittedText("你好")
            controller.selectCandidate(rows.first()) { rows = it }; drain()
            assertEquals(listOf("世界", "朋友"), rows)
            assertEquals("rime-prediction", controller.candidateIdentity("世界").source)
            var deletes = 0
            controller.backspace({ rows = it }, { deletes++ }); drain()
            assertTrue(rows.isEmpty()); assertEquals(0, deletes)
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
        first.performClick()
        assertEquals("旧0", chosen)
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
}
