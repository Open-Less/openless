package com.openless.app

import android.app.Activity
import android.app.Application
import android.os.Looper
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import android.widget.TextView
import java.io.File
import java.time.Duration
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.RobolectricTestRunner

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], application = Application::class)
class ImeChineseModesTest {
    // CI has no native stage. Replay rows in the same formats, or use the entire
    // generated dictionary directory when testing a device build.
    private fun dictionary(path: String): java.io.InputStream {
        System.getenv("IME_TEST_RIME_DIR")?.let { return File(it, path.substringAfter('/')).inputStream() }
        return when (path) {
            "rime/ice_8105.dict.yaml" -> "国\tguo\t3063867\n好\thao\t7259684\n你\tni\t1422192\n中\tzhong\t7680869\n人\tren\t100"
            "rime/zh.tsv" -> "zhongguo\t中国\t500000\nnihao\t你好\t332885\nmigaoyang\t米高扬\t56600\nzhongguoren\t中国人\t600000"
            "rime/wubi86.dict.yaml" -> "你\twq\t597727619\n中国\tkhlg\t1220000000\n你好\twqvb\t70500000\n仰泳\twqiy\t400000\n你\twqiy\t1490000000\n好\tvbg\t1780000000\n如出一辙\tvbgl\t1750000"
            else -> error(path)
        }.byteInputStream()
    }
    private fun View.tree(): List<View> = listOf(this) + if (this is ViewGroup) (0 until childCount).flatMap { getChildAt(it).tree() } else emptyList()
    private fun View.sizePanel() {
        measure(View.MeasureSpec.makeMeasureSpec(1080, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(900, View.MeasureSpec.EXACTLY))
        layout(0, 0, 1080, 900)
    }
    @Test fun pickerModesDecodeAcrossRealCodeBoundaries() {
        for ((mode, first, second) in listOf(Triple("double", "ni hc", "vsgo"), Triple("pinyin9", "64'426", "94664486"), Triple("wubi", "wqvb", "khlg"))) {
            val index = ImeChineseIndex(mode, ::dictionary)
            assertTrue(mode, "你好" in index.lookup(first))
            assertTrue(mode, "中国" in index.lookup(second))
            assertTrue(index.lookup("").isEmpty())
        }
    }
    @Test fun localCommitKeepsExactCodesAndTheirFrequencyAheadOfLongerRows() {
        val context = org.robolectric.RuntimeEnvironment.getApplication()
        val worker = java.util.concurrent.Executors.newSingleThreadExecutor()
        val commits = mutableListOf<String>()
        var mode = "pinyin9"
        val session = ImeLocalChineseSession(context, { mode }, { null }, ::dictionary, worker) { commits.add(it); ImePendingWrite.Outcome.APPLIED }
        try {
            assertEquals("644269264", ImeChineseCodes.t9("migaoyang"))
            for ((scheme, code, expected) in listOf(
                Triple("pinyin9", "64426", "你好"), Triple("pinyin9", "644269264", "米高扬"),
                Triple("pinyin9", "644262", "你好"), // unmatched tail falls back to 64426
                Triple("wubi", "wqiy", "你"), Triple("wubi", "vbg", "好"),
                Triple("wubi", "vbgl", "如出一辙"), Triple("wubi", "wqvb", "你好"),
                Triple("double", "nihc", "你好"), Triple("double", "vsgo", "中国"),
            )) {
                mode = scheme
                for (confirm in listOf(ImeKeyAction.Space, ImeKeyAction.Enter)) {
                    code.forEach { session.handle(ImeKeyAction.Text(it.toString())) }
                    session.handle(confirm)
                    worker.submit {}.get(15, java.util.concurrent.TimeUnit.SECONDS)
                    shadowOf(Looper.getMainLooper()).idle()
                    assertEquals("$scheme $code $confirm", listOf(expected), commits)
                    commits.clear()
                }
            }
        } finally { session.close() }
    }

    @Test fun switchAndTypeThroughPanelAndConfirmOnMainThread() {
        Robolectric.buildActivity(Activity::class.java).setup().use { host ->
            val activity = host.get()
            val prefs = activity.getSharedPreferences("openless_ime_ui", 0)
            var mode = "pinyin9"
            val commits = mutableListOf<String>()
            lateinit var session: ImeLocalChineseSession
            val panel = ImeTypingPanel(activity, ImePalette.resolve(false), View(activity), { session.handle(it) }, {}, { false }, {})
            activity.setContentView(panel)
            panel.renderKeyboard(ImeKeyboardLayer.LETTERS, ImeTypingLanguage.PINYIN, ImeLetterCase.LOWER, "回车", false)
            val worker = java.util.concurrent.Executors.newSingleThreadExecutor()
            session = ImeLocalChineseSession(activity, { mode }, { panel }, ::dictionary, worker) { commits.add(it); ImePendingWrite.Outcome.APPLIED }
            try {
                for ((id, code) in listOf("pinyin9" to "64426", "double" to "nihc", "wubi" to "wqvb")) {
                    session.reset(); ImeKeyboardModeConfig.activate(prefs, id)
                    mode = prefs.getString("ime_keyboard_choice", null)!!
                    session.render(); panel.sizePanel()
                    if (id == "pinyin9") {
                        val keys = panel.tree().filterIsInstance<TextView>().filter { it.isShown }.map { it.text.toString() }
                        assertTrue(keys.toString(), keys.containsAll(ImeChineseCodes.groups + listOf("分词", "重输", "符号", "空格", "回车")))
                        code.forEach { digit ->
                            val group = ImeChineseCodes.groups[digit - '2'].lowercase()
                            panel.findViewWithTag<View>("ime-key-t9-$digit $group").performClick()
                        }
                        worker.submit {}.get(15, java.util.concurrent.TimeUnit.SECONDS)
                        shadowOf(Looper.getMainLooper()).idleFor(50, java.util.concurrent.TimeUnit.MILLISECONDS)
                        panel.sizePanel()
                        val pill = panel.preeditHeadroom.tree().filterIsInstance<TextView>().map { it.text.toString() }
                        assertTrue(pill.toString(), "ni'hao" in pill)
                        assertFalse(pill.any { "64426" in it })
                    } else {
                        val letters = panel.tree().filter { it.tag?.toString()?.startsWith("ime-key-letters_") == true }
                        assertEquals(26, letters.size)
                        assertTrue(letters.all { it.contentDescription.toString().contains(' ') })
                        code.forEach { session.handle(ImeKeyAction.Text(it.toString())) }
                    }
                    session.handle(ImeKeyAction.Space)
                    worker.submit {}.get(15, java.util.concurrent.TimeUnit.SECONDS)
                    shadowOf(Looper.getMainLooper()).idle()
                    assertEquals(id, listOf("你好"), commits); commits.clear()
                }
            } finally { session.close() }
        }
    }
    @Config(qualifiers = "w1080dp-h1920dp-mdpi")
    @Test fun toolsCoverHandwritingAndEveryPageHasClickableTiles() {
        Robolectric.buildActivity(Activity::class.java).setup().use { host ->
            val c = host.get()
            val palette = ImePalette.resolve(false)
            val header = ImeKeyboardHeader(c, palette, TextView(c), null, {}, {}, {}, {})
            val selected = mutableListOf<String>()
            val panel = ImeTypingPanel(c, palette, header, {}, {}, { false }, {}, onToolbarRoute = { selected.add(it) })
            c.setContentView(panel)
            panel.showLocalChinese("handwriting", emptyList()) {}
            panel.sizePanel()
            val logo = panel.findViewWithTag<View>("ime-toolbar-more")
            assertEquals("OpenLess 工具", logo.contentDescription)
            logo.performClick()
            panel.sizePanel()
            val pager = panel.findViewWithTag<ImeToolPager>("ime-tool-pager")
            repeat(pager.pageCount) { index ->
                pager.showPage(index, false)
                panel.sizePanel()
                pager.showPage(index, false)
                // showPage recreates option cards to refresh the active mode.
                panel.sizePanel()
                val page = pager.findViewWithTag<View>("ime-tool-page-$index")
                if (index >= pager.pageCount - 2) {
                    val input = index == pager.pageCount - 2
                    val prefix = if (input) "ime-tools-input" else "ime-tools-keyboard-form"
                    val ids = if (input) ImeKeyboardChoices.all.map { it.id } else listOf("normal", "onehand", "floating", "thumb")
                    for (id in ids) {
                        val tile = pager.findViewWithTag<View>("$prefix-$id")
                        assertTrue("$prefix-$id", tile.isClickable && tile.isShown && tile.getGlobalVisibleRect(android.graphics.Rect()))
                    }
                    return@repeat
                }
                val tiles = page.tree().filter { it.tag?.toString()?.startsWith("ime-toolbar-") == true }
                assertTrue("page $index has no tool tiles", tiles.isNotEmpty())
                tiles.forEach { tile ->
                    val id = tile.tag.toString().removePrefix("ime-toolbar-")
                    val bounds = android.graphics.Rect(0, 0, tile.width, tile.height)
                    panel.offsetDescendantRectToMyCoords(tile, bounds)
                    assertTrue("$id $bounds, pager ${pager.width}x${pager.height}, scroll ${pager.scroll.scrollX}",
                        tile.isShown && !bounds.isEmpty && tile.getGlobalVisibleRect(android.graphics.Rect()))
                    val now = android.os.SystemClock.uptimeMillis()
                    for (action in listOf(MotionEvent.ACTION_DOWN, MotionEvent.ACTION_UP)) {
                        val event = MotionEvent.obtain(now, now, action, bounds.exactCenterX(), bounds.exactCenterY(), 0)
                        panel.dispatchTouchEvent(event)
                        event.recycle()
                    }
                    shadowOf(Looper.getMainLooper()).idle()
                    assertEquals(id, selected.lastOrNull())
                }
            }
            assertEquals(ImeToolbarConfig.tools.keys.toList(), selected)
            logo.performClick()
            assertFalse(pager.isShown)
        }
    }
    @Test fun t9LongPressConsumesReleaseForAllDigits() {
        Robolectric.buildActivity(Activity::class.java).setup().use { host ->
            val c = host.get()
            val actions = mutableListOf<ImeKeyAction>()
            val panel = ImeTypingPanel(c, ImePalette.resolve(false), View(c), { actions.add(it) }, {}, { false }, {})
            c.setContentView(panel)
            panel.showLocalChinese("pinyin9", emptyList()) {}
            panel.sizePanel()
            for (digit in 1..9) {
                val name = if (digit == 1) "分词" else "$digit ${ImeChineseCodes.groups[digit - 2].lowercase()}"
                val key = panel.findViewWithTag<View>("ime-key-t9-$name")
                val start = android.os.SystemClock.uptimeMillis()
                fun send(action: Int) {
                    val e = MotionEvent.obtain(start, android.os.SystemClock.uptimeMillis(), action, 10f, 10f, 0)
                    key.dispatchTouchEvent(e); e.recycle()
                }
                send(MotionEvent.ACTION_DOWN)
                shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(800))
                send(MotionEvent.ACTION_UP)
                shadowOf(Looper.getMainLooper()).idle()
                assertEquals(listOf(ImeKeyAction.Text("$digit", true)), actions)
                actions.clear()
            }
        }
    }
    @Test fun squareInkKeepsItsAspectOnWideBoards() {
        for (width in listOf(800, 1000)) {
            var ink: InkStrokes = emptyList()
            val view = ImeHandwritingView(org.robolectric.RuntimeEnvironment.getApplication()) { ink = it }
            view.layout(0, 0, width, 400)
            for ((action, x, y) in listOf(Triple(0, 50f, 50f), Triple(2, 250f, 50f), Triple(1, 250f, 250f))) {
                val event = MotionEvent.obtain(0, 10, action, x, y, 0)
                view.feed(event); event.recycle()
            }
            val encoded = ImeStrokeEncoder.encode(ink)!!
            for (axis in 0..1) assertEquals(1f, (0 until 96).sumOf { encoded[4*it+axis].toDouble() }.toFloat(), .0001f)
        }
    }

    @Test fun chineseRankingResolvesCloseDashesButKeepsStrongSymbolsAndRareWinners() {
        val ranking = ChineseInkRanking(listOf("一", "-", "_", "龘"), mapOf("一" to .9f, "龘" to .1f))
        val close = floatArrayOf(5f, 5.9f, 6f, 5.5f)
        ranking.adjust(close)
        assertEquals(5.72f, close[0], .001f)
        assertEquals(close[0], close.max(), 0f)
        val strong = floatArrayOf(5f, 8f, 9f, 6f)
        ranking.adjust(strong)
        assertArrayEquals(floatArrayOf(5.72f, 8f, 9f, 6f), strong, .001f)
        assertTrue(strong[3] > strong[0])
    }

    @Test fun inkWaitsForPenPauseAndStrokePanelUsesSameHeight() {
        Robolectric.buildActivity(Activity::class.java).setup().use { host ->
            val activity = host.get()
            val panel = ImeTypingPanel(activity, ImePalette.resolve(false), View(activity), {}, {}, { false }, {})
            activity.setContentView(panel)
            val results = mutableListOf<String>()
            val worker = java.util.concurrent.Executors.newSingleThreadExecutor()
            val session = ImeLocalChineseSession(activity, { "handwriting" }, { panel }, worker = worker, autoWrite = { first ->
                results.add(first)
                val replace: (String) -> Unit = { results[results.lastIndex] = it }
                replace
            }) { results.add(it); ImePendingWrite.Outcome.APPLIED }
            session.render()
            panel.sizePanel()
            val canvas = panel.tree().filterIsInstance<ImeHandwritingView>().single()
            assertTrue(canvas.width > 900 && canvas.height > 400)
            fun writeCharacter(pauseAfterFirst: Boolean = false) {
                val before = results.toList()
                var lastUp = 0L
                fun idleUntil(ms: Long) {
                    val remaining = lastUp + ms - android.os.SystemClock.uptimeMillis()
                    assertTrue("Missed pen-up + $ms ms by ${-remaining} ms", remaining >= 0L)
                    shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(remaining))
                }
                for ((strokeIndex, line) in ImeHandwritingRecognizerTest.fixtures.first().second.withIndex()) {
                    line.forEachIndexed { i, (x, y) ->
                        val action = when (i) { 0 -> MotionEvent.ACTION_DOWN; line.lastIndex -> MotionEvent.ACTION_UP; else -> MotionEvent.ACTION_MOVE }
                        val event = MotionEvent.obtain(0, i * 12L, action, x * canvas.height, y * canvas.height, 0)
                        if (action == MotionEvent.ACTION_UP) lastUp = android.os.SystemClock.uptimeMillis()
                        canvas.feed(event); event.recycle()
                    }
                    if (pauseAfterFirst && strokeIndex == 0) {
                        shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(240))
                        worker.submit {}.get(15, java.util.concurrent.TimeUnit.SECONDS)
                        shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(300))
                        assertEquals(before, results)
                    } else shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(60))
                }
                assertEquals(pauseAfterFirst, session.composing)
                idleUntil(240)
                assertTrue(session.composing)
                worker.submit {}.get(15, java.util.concurrent.TimeUnit.SECONDS)
                shadowOf(Looper.getMainLooper()).idle()
                panel.sizePanel()
                assertTrue(panel.tree().any { it.isShown && it.contentDescription == "你" })
                assertFalse(canvas.acceptsCandidatesFor(emptyList()))
                idleUntil(599)
                assertEquals(before, results)
                idleUntil(600)
                panel.sizePanel()
            }
            writeCharacter()
            assertEquals(listOf("你"), results)
            assertTrue(canvas.acceptsCandidatesFor(emptyList()))
            val other = ImeHandwritingRecognizer.get(activity).recognize(ImeHandwritingRecognizerTest.fixtures.first().second)[1].text
            panel.tree().first { it.isShown && it.contentDescription == other }.performClick()
            assertEquals(listOf(other), results)
            writeCharacter(pauseAfterFirst = true)
            writeCharacter()
            assertEquals(listOf(other, "你", "你"), results)
            panel.tree().first { it.isShown && it.contentDescription == other }.performClick()
            assertEquals(listOf(other, "你", other), results)
            assertFalse(session.composing)
            session.close()
            val stroke = ImeStrokePanel(activity, ImePalette.resolve(false), View(activity), false, {}, {}, {})
            panel.sizePanel()
            val keyboardHeight = panel.height
            activity.setContentView(stroke); stroke.sizePanel()
            assertEquals(keyboardHeight, stroke.height)
            val labels = stroke.tree().filterIsInstance<TextView>().map { it.text.toString().substringAfter('\n') }
            assertTrue(labels.containsAll(listOf("一", "丨", "丿", "丶", "乛", "？")))
            val repo = StrokeInputRepository(activity)
            try {
                assertTrue("你" in repo.fallbackCandidates("psp*spn"))
                assertTrue("好" in repo.fallbackCandidates("zphzsh"))
            } finally { repo.shutdown() }
        }
    }
}
