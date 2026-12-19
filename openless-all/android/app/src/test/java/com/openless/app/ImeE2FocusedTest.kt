package com.openless.app

import android.app.Activity
import android.app.Application
import android.graphics.Rect
import android.os.Looper
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import android.widget.TextView
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import java.time.Duration

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], application = Application::class, qualifiers = "w1080dp-h1920dp")
class ImeE2FocusedTest {
    private val palette = ImePalette.resolve(false)
    private fun attach(activity: Activity, panel: View) {
        // Keep the IME at a fixed height during delayed presses; a full-screen
        // Activity relayout would correctly cancel the gesture on resize.
        activity.setContentView(android.widget.FrameLayout(activity).apply {
            addView(panel, android.widget.FrameLayout.LayoutParams(1080, 900))
        })
    }
    private fun layout(root: View) {
        root.measure(View.MeasureSpec.makeMeasureSpec(1080, View.MeasureSpec.EXACTLY),
            View.MeasureSpec.makeMeasureSpec(900, View.MeasureSpec.EXACTLY))
        root.layout(0, 0, 1080, 900)
    }
    private fun send(root: ViewGroup, key: View, action: Int) {
        val rect = Rect(0, 0, key.width, key.height)
        root.offsetDescendantRectToMyCoords(key, rect)
        val event = MotionEvent.obtain(0, android.os.SystemClock.uptimeMillis(), action, rect.exactCenterX(), rect.exactCenterY(), 0)
        try { root.dispatchTouchEvent(event) } finally { event.recycle() }
    }
    private fun tree(v: View): List<View> = listOf(v) + if (v is ViewGroup) (0 until v.childCount).flatMap { tree(v.getChildAt(it)) } else emptyList()
    private fun idle(ms: Long) = shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(ms))

    @Test fun replacementSpacesRouteTapAllTargetsCancelAndRejectedHold() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c = owner.get()
            c.getSharedPreferences("openless_ime_ui", 0).edit().putInt("ime_hold_delay", 300).commit()
            val actions = mutableListOf<ImeKeyAction>()
            val released = mutableListOf<ImeVoiceSlide.Target>()
            var accept = true
            var starts = 0
            val panel = ImeTypingPanel(c, palette, View(c), { actions.add(it) }, {}, { starts++; accept }, {}, onVoiceRelease = { released.add(it) })
            attach(c, panel)
            for (mode in listOf("pinyin9", "handwriting")) {
                accept = true
                actions.clear(); released.clear()
                panel.showLocalChinese(mode, emptyList()) {}
                idle(16); layout(panel)
                val key = panel.findViewWithTag<View>(if (mode == "pinyin9") "ime-t9-space" else "ime-handwriting-space")
                send(panel, key, MotionEvent.ACTION_DOWN); send(panel, key, MotionEvent.ACTION_UP)
                assertEquals(listOf(ImeKeyAction.Space), actions)
                val targets = listOf(ImeVoiceSlide.Target.POLISH, ImeVoiceSlide.Target.CANCEL, ImeVoiceSlide.Target.TRANSLATE)
                for (i in targets.indices) {
                    send(panel, key, MotionEvent.ACTION_DOWN); idle(320); layout(panel)
                    panel.renderVoice("录音中", true, false); layout(panel)
                    val row = requireNotNull(panel.findViewWithTag<ImeVoiceTargetRow>("ime-voice-slide-targets"))
                    val rect = row.visibleTargetRects()[i]
                    assertFalse(rect.isEmpty)
                    for (action in listOf(MotionEvent.ACTION_MOVE, MotionEvent.ACTION_UP)) {
                        val e = MotionEvent.obtain(0, android.os.SystemClock.uptimeMillis(), action, rect.exactCenterX(), rect.exactCenterY(), 0)
                        try { panel.dispatchTouchEvent(e) } finally { e.recycle() }
                    }
                    assertEquals("$mode $rect", targets[i], released.last())
                    panel.renderVoice("", false, false)
                    assertNull(panel.findViewWithTag<View>("ime-voice-slide-targets"))
                }
                send(panel, key, MotionEvent.ACTION_DOWN); idle(320); send(panel, key, MotionEvent.ACTION_CANCEL)
                assertEquals(targets + ImeVoiceSlide.Target.CANCEL, released)
                accept = false
                send(panel, key, MotionEvent.ACTION_DOWN); idle(320); send(panel, key, MotionEvent.ACTION_UP)
                send(panel, key, MotionEvent.ACTION_DOWN); panel.cancelInteractions(); idle(320); send(panel, key, MotionEvent.ACTION_UP)
                assertEquals(1, actions.size)
                assertEquals(4, released.size)
            }
            assertEquals(10, starts)
        }
    }

    @Test fun doubleAndWubiKeepGridHoldAndNeverInsertSpaceOnRelease() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c = owner.get()
            val released = mutableListOf<ImeVoiceSlide.Target>()
            val panel = ImeTypingPanel(c, palette, View(c), { fail("unexpected $it") }, {}, { true }, {},
                onVoiceRelease = { released.add(it) })
            attach(c, panel)
            for (mode in listOf("double", "wubi")) {
                panel.showLocalChinese(mode, emptyList()) {}
                panel.renderKeyboard(ImeKeyboardLayer.LETTERS, ImeTypingLanguage.PINYIN, ImeLetterCase.LOWER, "回车", false)
                idle(16); layout(panel)
                val space = requireNotNull(panel.findViewWithTag<View>("ime-key-space"))
                send(panel, space, MotionEvent.ACTION_DOWN); idle(650); layout(panel)
                assertTrue(panel.findViewWithTag<View>("ime-voice-slide-targets").isShown)
                send(panel, space, MotionEvent.ACTION_UP)
            }
            assertEquals(List(2) { ImeVoiceSlide.Target.NORMAL }, released)
        }
    }

    @Test fun fixedRailsHaveFourEqualCellsAndCommitInOrder() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c = owner.get()
            val marks = listOf("，", "。", "？", "！")
            val output = mutableListOf<String>()
            val t9 = ImeTypingPanel(c, palette, View(c), { output.add((it as ImeKeyAction.Text).value) }, {}, { false }, {})
            t9.showLocalChinese("pinyin9", emptyList()) {}
            val commands = mutableListOf<String>()
            val stroke = ImeStrokePanel(c, palette, View(c), false, { commands.add(it) }, { output.add(it) }, { fail() })
            for ((panel, tags) in listOf(
                t9 to listOf("ime-t9-punctuation"),
                stroke to (0..3).map { "ime-stroke-punctuation-$it" },
            )) {
                c.setContentView(panel); idle(16); layout(panel)
                val keys = if (tags.size == 1) {
                    val rail = panel.findViewWithTag<ViewGroup>(tags[0])
                    assertFalse(rail.canScrollVertically(1) || rail.canScrollVertically(-1))
                    assertFalse(rail.parent is android.widget.ScrollView)
                    (0 until rail.childCount).map { rail.getChildAt(it) as TextView }
                } else tags.map { panel.findViewWithTag<View>(it) as TextView }
                assertEquals(marks, keys.map { it.text.toString() })
                assertTrue(keys.minOf { it.height } > 0 && keys.maxOf { it.height } - keys.minOf { it.height } <= 1)
                output.clear(); keys.forEach { it.performClick() }; assertEquals(marks, output)
            }
            for (name in listOf("横", "竖", "撇", "点", "折", "通配符", "分词", "退格", "清除笔画编码")) {
                tree(stroke).first { it.contentDescription == name }.performClick()
            }
            assertEquals(listOf("h", "s", "p", "n", "z", "*", "segment", "backspace", "clear"), commands)
        }
    }

    @Test fun strokePrefixRevisionUndoAndDeferredBoundaries() {
        val queries = mutableListOf<(List<String>) -> Unit>()
        val commits = mutableListOf<String>()
        var writable = true
        val input = StrokeComposition({ _, _, done -> queries.add(done) }, { writable && commits.add(it) }, { _, _, _ -> }) {}
        "hspnz*".forEach { input.append(it.toString()) }
        assertEquals("hspnz*", input.code)
        queries.last()(listOf("旧")); val stale = input.revision
        assertTrue(input.backspace()); assertEquals("hspnz", input.code)
        assertFalse(input.select(stale, "旧")); assertTrue(input.matches.isEmpty())
        queries.first()(listOf("迟")); assertTrue(input.matches.isEmpty())
        input.dispatch(true) { input.segment() }
        input.dispatch(false) { input.append("p") }
        queries.last()(listOf("我")); assertEquals("我", input.prefix); assertEquals("p", input.code)
        input.dispatch(true) { input.confirm() }
        queries.last()(listOf("们", "他")); assertEquals(listOf("我们"), commits)
        assertFalse(input.backspace())
        input.append("h"); queries.last()(listOf("一", "十", "十")); assertEquals(2, input.matches.size)
        writable = false; assertFalse(input.select(input.revision, "十")); assertEquals("h", input.code)
        writable = true; assertTrue(input.select(input.revision, "十")); assertEquals(listOf("我们", "十"), commits)
        input.append("s"); input.dispatch(true) { input.confirm() }; input.reset(); queries.last()(listOf("中"))
        assertTrue(input.matches.isEmpty()); assertEquals(2, commits.size)
    }

    @Test fun commonCharactersRankOnVariedPenTrajectories() {
        val engine = ImeHandwritingRecognizer.get(org.robolectric.RuntimeEnvironment.getApplication())
        fun stroke(vararg xy: Int) = xy.toList().chunked(2).map { (x,y) -> x / 100f to y / 100f }
        val samples = mapOf(
            "一" to listOf(stroke(12,51, 50,49, 87,47)),
            "十" to listOf(stroke(12,41, 87,38), stroke(49,9, 50,93)),
            "人" to listOf(stroke(49,10, 45,47, 29,72, 10,88), stroke(48,39, 67,72, 88,87)),
            "二" to listOf(stroke(24,26, 73,24), stroke(10,76, 92,73)),
            "三" to listOf(stroke(20,20, 80,18), stroke(27,48, 74,46), stroke(10,80, 90,77)),
            "大" to listOf(stroke(15,39, 85,36), stroke(52,9, 48,46, 35,73, 11,91), stroke(50,43, 67,73, 87,89)),
            "口" to listOf(stroke(19,22, 22,80), stroke(20,24, 82,20, 77,77), stroke(22,77, 78,75)),
            "中" to listOf(stroke(14,30, 17,66), stroke(15,31, 85,28, 82,64), stroke(17,63, 82,61), stroke(50,8, 49,93)),
        )
        val results = samples.mapValues { engine.recognize(it.value).map { c -> c.text } }
        assertTrue(results.toString(), results.all { (word, words) -> word in words.take(3) })
        assertTrue(results.toString(), results.count { (word, words) -> word == words.first() } >= 7)
    }

    @Test fun inkBoardBatchedSamplesPauseAndFrequentFirstChoices() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c = owner.get()
            val panel = ImeTypingPanel(c, palette, View(c), {}, {}, { false }, {})
            c.setContentView(panel)
            var ink = emptyList<List<Pair<Float,Float>>>()
            panel.showLocalChinese("handwriting", emptyList()) { ink = it }
            idle(16); layout(panel)
            val canvas = tree(panel).filterIsInstance<ImeHandwritingView>().single { it.isShown }
            assertTrue(canvas.width > 900 && canvas.height > 400)
            val labels = tree(panel).filterIsInstance<TextView>().filter { it.isShown }.map { it.text.toString() }
            assertTrue(labels.contains("自由手写"))
            fun row(tag: String) = tree(panel.findViewWithTag<View>(tag)).filterIsInstance<TextView>().map { it.text.toString() }
            assertEquals(listOf("⌫", "，", "。", "？", "！"), row("ime-handwriting-side"))
            assertEquals(listOf("符号", "中/英", "空格", "半/全", "123", "回车"), row("ime-handwriting-controls"))
            tree(panel).filterIsInstance<TextView>().single { it.text == "半/全" }.performClick()
            assertEquals(listOf("⌫", ",", ".", "?", "!"), row("ime-handwriting-side"))
            fun event(action: Int, x: Float, y: Float) {
                val e = MotionEvent.obtain(0, 1, action, x, y, 0)
                if (action == MotionEvent.ACTION_MOVE) e.addBatch(5, x + 40, y + 40, 1f, 1f, 0)
                canvas.feed(e); e.recycle()
            }
            event(0, 10f, 20f); event(2, 100f, 50f); event(1, 300f, 60f); idle(120)
            event(0, 20f, 40f); event(1, 250f, 80f); idle(200); assertTrue(ink.isEmpty()); idle(50)
            assertEquals(listOf(4, 2), ink.map { it.size })
            assertTrue(panel.acceptsLocalInk(ink))
            val previous = ink
            event(0, 40f, 40f); assertFalse(panel.acceptsLocalInk(previous))
            event(1, 50f, 60f); assertFalse(panel.acceptsLocalInk(previous))
            assertTrue(canvas.backstroke()); assertEquals(2, ink.size)
            assertTrue(canvas.backstroke()); assertEquals(1, ink.size)
            val engine = ImeHandwritingRecognizer.get(c)
            for ((word, sample) in ImeHandwritingRecognizerTest.fixtures) {
                val result = engine.recognize(sample.map { line -> line.map { (x,y) -> x * .82f to y * .94f } })
                assertTrue("$word $result", result.size > 1 && result.first().text == word)
                val a = sample[0].last(); val b = sample[1].first()
                val bridge = (1..12).map { n ->
                    a.first + (b.first-a.first)*n/13f to a.second + (b.second-a.second)*n/13f
                }
                val joined = listOf(sample[0] + bridge + sample[1]) + sample.drop(2)
                val alternatives = engine.recognize(joined)
                assertTrue("$word $alternatives", alternatives.any { it.text == word })
            }
        }
    }
}
