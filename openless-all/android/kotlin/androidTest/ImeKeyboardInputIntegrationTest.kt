package com.openless.app

import android.text.InputType
import android.view.inputmethod.EditorInfo
import android.widget.EditText
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import java.io.File
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit

/** Real bundled Rime + native actor + EditableInputConnection, not a dictionary mock. */
@RunWith(AndroidJUnit4::class)
class ImeKeyboardInputIntegrationTest {
    @Test fun handwritingSurfaceTouchRecognizesAndCandidateClickCommits() {
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        val context = instrumentation.targetContext
        lateinit var edit: EditText
        lateinit var port: AndroidImeLivePort
        lateinit var panel: ImeTypingPanel
        lateinit var model: ImeLiveSession
        val states = LinkedBlockingQueue<List<ImeLiveRow>>()
        var lastHint = ""
        var recognized = ""
        instrumentation.runOnMainSync {
            edit = EditText(context).apply { inputType = InputType.TYPE_CLASS_TEXT }
            port = AndroidImeLivePort(requireNotNull(edit.onCreateInputConnection(EditorInfo())), "8515", { true }, { true })
            panel = ImeTypingPanel(context, ImePalette.resolve(false), android.view.View(context), {}, {}, { false }, {})
        }
        model = ImeLiveSession(OpenLessNative::nativeImeActorLiveCall, port,
            object : ImeLiveDecoder { override fun decode(raw: String) = java.util.concurrent.CompletableFuture.completedFuture(emptyList<String>()) },
            { raw, rows, hint -> instrumentation.runOnMainSync {
                lastHint = hint
                panel.setStudioOwner(model); panel.showHandwritingKeyboard(true)
                panel.submitCandidates(rows.map { row -> ImeTypingPanel.Candidate(row.text, { model.choose(row) }) }, raw, hint)
                states.offer(rows)
            } }, {}, proConfig = "{\"handwriting\":true}",
            studio = { state -> instrumentation.runOnMainSync { panel.renderStudio(state) } },
            recognizeHandwriting = { ink -> ImeHandwritingRecognizer.get(context).recognize(ink).map { it.text to it.confidence }.also { recognized = "${ink.size} strokes: $it" } })
        fun awaitWord(word: String): List<ImeLiveRow> {
            val deadline = System.nanoTime() + TimeUnit.SECONDS.toNanos(30)
            while (System.nanoTime() < deadline) {
                val rows = states.poll(100, TimeUnit.MILLISECONDS) ?: continue
                if (word.isEmpty() || rows.any { it.text == word }) return rows
            }
            error("No handwriting candidate $word; blocked=${model.blocked}; hint=$lastHint; recognized=$recognized")
        }
        fun descendants(view: android.view.View): List<android.view.View> = listOf(view) +
            if (view is android.view.ViewGroup) (0 until view.childCount).flatMap { descendants(view.getChildAt(it)) } else emptyList()
        try {
            model.start(JSONObject().put("dataset", "11").put("replica", "auto")
                .put("asset_dir", File(context.filesDir, "ime-native-assets-v1").absolutePath).toString()) { OpenLessRime.prepareNativeLexicon(context) }
            awaitWord("")
            // Simulate an already-open tools panel before choosing handwriting.
            instrumentation.runOnMainSync {
                panel.restorePresentation(panel.presentation().copy(tools = true))
                panel.showHandwritingKeyboard(true)
                panel.measure(android.view.View.MeasureSpec.makeMeasureSpec(1080, android.view.View.MeasureSpec.EXACTLY), android.view.View.MeasureSpec.makeMeasureSpec(900, android.view.View.MeasureSpec.EXACTLY))
                panel.layout(0, 0, 1080, 900)
                val canvas = descendants(panel).filterIsInstance<ImeHandwritingView>().first { it.width > 0 && it.parent is android.widget.FrameLayout && it.visibility == android.view.View.VISIBLE && it.contentDescription != null && (it.parent as android.view.View).visibility == android.view.View.VISIBLE && it.isFocusable }
                assertTrue(canvas.width > 0 && canvas.height > 0)
                val bounds = android.graphics.Rect(0, 0, canvas.width, canvas.height)
                panel.offsetDescendantRectToMyCoords(canvas, bounds)
                val touches = mutableListOf<Int>()
                canvas.setOnTouchListener { _, e -> touches.add(e.actionMasked); false }
                val time = android.os.SystemClock.uptimeMillis()
                val strokes = listOf(
                    listOf(.32f to .12f,.34f to .18f,.27f to .33f,.17f to .46f,.07f to .53f),
                    listOf(.27f to .36f,.28f to .46f,.26f to .68f,.25f to .83f),
                    listOf(.55f to .10f,.58f to .15f,.53f to .28f,.46f to .40f,.40f to .46f),
                    listOf(.50f to .36f,.69f to .31f,.79f to .30f,.81f to .33f,.73f to .44f),
                    listOf(.58f to .43f,.62f to .48f,.62f to .81f,.60f to .85f,.49f to .80f),
                    listOf(.45f to .57f,.43f to .65f,.39f to .73f),
                    listOf(.73f to .56f,.80f to .62f,.85f to .69f,.86f to .73f))
                var tick = time
                for (stroke in strokes) for ((index, point) in stroke.withIndex()) {
                    val action = when(index) { 0 -> android.view.MotionEvent.ACTION_DOWN; stroke.lastIndex -> android.view.MotionEvent.ACTION_UP; else -> android.view.MotionEvent.ACTION_MOVE }
                    val e = android.view.MotionEvent.obtain(time, tick++, action, bounds.left + canvas.width * point.first, bounds.top + canvas.height * point.second, 0)
                    try { assertTrue(panel.dispatchTouchEvent(e)) } finally { e.recycle() }
                }
                assertEquals(7, touches.count { it == android.view.MotionEvent.ACTION_UP })
            }
            awaitWord("你")
            instrumentation.runOnMainSync {
                val candidate = descendants(panel).filterIsInstance<android.widget.TextView>().first { it.text.toString() == "你" && it.isClickable }
                assertEquals(android.view.View.VISIBLE, candidate.visibility)
                candidate.performClick()
            }
            val deadline = System.nanoTime() + TimeUnit.SECONDS.toNanos(20)
            while (System.nanoTime() < deadline) {
                var committed = false
                instrumentation.runOnMainSync { committed = edit.text.toString() == "你" }
                if (committed) return
                states.poll(100, TimeUnit.MILLISECONDS)
            }
            instrumentation.runOnMainSync { assertEquals("你", edit.text.toString()) }
        } finally { model.close().get(10, TimeUnit.SECONDS) }
    }

    @Test fun rawEnterCommitsSpellingBeforeDelayedDecoderCompletes() {
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        val context = instrumentation.targetContext
        lateinit var edit: EditText
        lateinit var port: AndroidImeLivePort
        instrumentation.runOnMainSync {
            edit = EditText(context).apply { inputType = InputType.TYPE_CLASS_TEXT; setText(""); setSelection(0) }
            port = AndroidImeLivePort(requireNotNull(edit.onCreateInputConnection(EditorInfo())), "8514", { true }, { true })
        }
        val pending = java.util.concurrent.CompletableFuture<List<String>>()
        val views = LinkedBlockingQueue<Pair<String, List<ImeLiveRow>>>()
        val model = ImeLiveSession(OpenLessNative::nativeImeActorLiveCall, port,
            object : ImeLiveDecoder { override fun decode(raw: String) = pending },
            { raw, rows, _ -> views.offer(raw to rows) }, {})
        fun await(predicate: (Pair<String, List<ImeLiveRow>>) -> Boolean) {
            val deadline = System.nanoTime() + TimeUnit.SECONDS.toNanos(30)
            while (System.nanoTime() < deadline) {
                val next = views.poll(100, TimeUnit.MILLISECONDS) ?: continue
                if (predicate(next)) return
            }
            error("Raw Enter timeout; blocked=${model.blocked}")
        }
        try {
            model.start(JSONObject().put("dataset", "11").put("replica", "auto")
                .put("asset_dir", File(context.filesDir, "ime-native-assets-v1").absolutePath).toString()) { OpenLessRime.prepareNativeLexicon(context) }
            await { it.first.isEmpty() }
            model.input("nihao"); await { it.first == "nihao" }
            model.commitRaw(); await { it.first.isEmpty() }
            instrumentation.runOnMainSync { assertEquals("nihao", edit.text.toString()) }
            pending.complete(listOf("你好"))
            instrumentation.waitForIdleSync()
            instrumentation.runOnMainSync { assertEquals("nihao", edit.text.toString()) }
        } finally { pending.complete(emptyList()); model.close() }
    }

    @Test fun allLocalKeyboardsDecodeChooseCommitAndSwitchWithoutExperimentConsent() {
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        val context = instrumentation.targetContext
        val prefs = context.getSharedPreferences("ime-keyboard-input-test", 0)
        prefs.edit().clear().commit()
        val owner = ImeWriterOwner()
        lateinit var edit: EditText
        lateinit var port: AndroidImeLivePort
        instrumentation.runOnMainSync {
            edit = EditText(context).apply { inputType = InputType.TYPE_CLASS_TEXT; setText(""); setSelection(0) }
            port = AndroidImeLivePort(requireNotNull(edit.onCreateInputConnection(EditorInfo())), "8513", { true }, { true })
            assertNotNull(port.readNow())
        }
        var expected = ""
        try {
            // Return to each engine after unrelated layouts, including handwriting/T9.
            for (id in listOf("pinyin26", "pinyin9", "wubi", "double", "handwriting", "english", "stroke", "double", "pinyin26", "handwriting", "pinyin9", "wubi")) {
                assertFalse(owner.blocked)
                if (id == "stroke") {
                    val repository = StrokeInputRepository(context)
                    try {
                        val result = LinkedBlockingQueue<List<String>>()
                        repository.searchAsync("h", "") { result.offer(it) }
                        val candidates = requireNotNull(result.poll(30, TimeUnit.SECONDS))
                        assertTrue(candidates.toString(), "一" in candidates)
                        instrumentation.runOnMainSync { edit.onCreateInputConnection(EditorInfo())!!.commitText("一", 1) }
                        expected += "一"
                    } finally { repository.shutdown() }
                } else {
                    ImeKeyboardModeConfig.activate(prefs, id)
                    assertFalse(prefs.getBoolean("ime_actor_enabled", false))
                    assertFalse(prefs.getBoolean("ime_actor_learning", false))
                    val config = ImeKeyboardModeConfig.sessionConfig(prefs)
                    val decoder = ImeLiveRimeDecoder(context, id != "english", config.optString("scheme", "full"))
                    val views = LinkedBlockingQueue<Pair<String, List<ImeLiveRow>>>()
                    val model = ImeLiveSession(OpenLessNative::nativeImeActorLiveCall, port, decoder,
                        { raw, rows, _ -> views.offer(raw to rows) }, {}, english = id == "english", proConfig = config.toString(), writerOwner = owner)
                    fun await(predicate: (Pair<String, List<ImeLiveRow>>) -> Boolean): Pair<String, List<ImeLiveRow>> {
                        val deadline = System.nanoTime() + TimeUnit.SECONDS.toNanos(40)
                        var last: Pair<String, List<ImeLiveRow>>? = null
                        while (System.nanoTime() < deadline) {
                            val next = views.poll(100, TimeUnit.MILLISECONDS) ?: continue
                            last = next
                            if (predicate(next)) return next
                        }
                        error("$id candidate timeout: $last; blocked=${model.blocked}")
                    }
                    try {
                        model.start(JSONObject().put("dataset", "11").put("replica", "auto")
                            .put("asset_dir", File(context.filesDir, "ime-native-assets-v1").absolutePath).toString()) { OpenLessRime.prepareNativeLexicon(context) }
                        await { it.first.isEmpty() }
                        val word = when (id) { "wubi" -> "你"; "handwriting" -> "一"; "english" -> "hello"; else -> "你好" }
                        if (id == "handwriting") model.recognizeInk(listOf(listOf(.1f to .5f, .9f to .5f)))
                        else model.input(when (id) { "wubi" -> "wqiy"; "double" -> "nihc"; "pinyin9" -> "64426"; "english" -> "hello"; else -> "nihao" })
                        val rows = if (id == "pinyin9") {
                            // T9 is ambiguous: do not assume a particular word is on page one.
                            val syllables = await { it.second.any { row -> row.id == "t9:ni" } }.second
                            val syllable = syllables.first { it.id == "t9:ni" }
                            model.selectT9(syllable)
                            var page = await { it.second.any { row -> row.id == "t9:ni" && row.revision != syllable.revision } }.second
                            var attempts = 0
                            while (page.none { it.text == word } && attempts++ < 20) {
                                val previousSize = page.size
                                val load = model.nextPageLoader() ?: error("$id no next batch: $page")
                                load()
                                page = await { state -> state.second.size > previousSize }.second
                            }
                            page
                        } else await { it.second.any { row -> row.text == word } }.second
                        assertFalse(model.blocked)
                        model.choose(rows.first { it.text == word })
                        await { it.first.isEmpty() }
                        expected += word
                        instrumentation.runOnMainSync { assertEquals("commit $id", expected, edit.text.toString()) }
                        // Deliberately leave an unconfirmed draft; mode retirement discards it.
                        model.input("x"); await { it.first == "x" }
                    } finally { owner.retire(model).get(10, TimeUnit.SECONDS); decoder.close() }
                }
                instrumentation.runOnMainSync { assertEquals("after switch $id", expected, edit.text.toString()) }
            }
        } finally { prefs.edit().clear().commit() }
    }
}
