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
            send(MotionEvent.ACTION_DOWN,start); send(MotionEvent.ACTION_MOVE,end); send(MotionEvent.ACTION_UP,end)
            assertEquals(2,traces.size)
            assertTrue(traces.last().first().first < traces.last().last().first)
        }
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
            assertEquals(listOf("你好", "拟好"),decoder.decode("nihao").get(3,TimeUnit.SECONDS))
            assertEquals(2,sets)
            assertEquals(1,menuReads)
        } finally { decoder.close() }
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
                    "plan_pro" -> listOf(JSONObject().put("event","pro_planned").put("queries",JSONArray()).put("ticket","1"))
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
