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
            "rime/ice_8105.dict.yaml" -> "国\tguo\t3063867\n好\thao\t7259684\n你\tni\t1422192\n中\tzhong\t7680869"
            "rime/zh.tsv" -> "zhongguo\t中国\t500000\nnihao\t你好\t332885"
            "rime/wubi86.dict.yaml" -> "你\twq\t597727619\n中国\tkhlg\t1220000000\n你好\twqvb\t70500000"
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
            session = ImeLocalChineseSession(activity, { mode }, { panel }, ::dictionary, worker) { commits.add(it) }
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
                        assertTrue(pill.toString(), "ni'hao│" in pill)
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
    @Test fun inkWaitsForPenPauseAndStrokePanelUsesSameHeight() {
        Robolectric.buildActivity(Activity::class.java).setup().use { host ->
            val activity = host.get()
            val panel = ImeTypingPanel(activity, ImePalette.resolve(false), View(activity), {}, {}, { false }, {})
            activity.setContentView(panel)
            val results = mutableListOf<String>()
            val worker = java.util.concurrent.Executors.newSingleThreadExecutor()
            val session = ImeLocalChineseSession(activity, { "handwriting" }, { panel }, worker = worker) { results.add(it) }
            session.render()
            panel.sizePanel()
            val canvas = panel.tree().filterIsInstance<ImeHandwritingView>().single()
            assertTrue(canvas.width > 900 && canvas.height > 400)
            for (line in ImeHandwritingRecognizerTest.fixtures.first().second) {
                line.forEachIndexed { i, (x, y) ->
                    val action = when (i) { 0 -> MotionEvent.ACTION_DOWN; line.lastIndex -> MotionEvent.ACTION_UP; else -> MotionEvent.ACTION_MOVE }
                    val event = MotionEvent.obtain(0, i * 12L, action, x * canvas.width, y * canvas.height, 0)
                    canvas.feed(event); event.recycle()
                }
                shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(60))
            }
            assertFalse(session.composing)
            shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(240))
            assertTrue(session.composing)
            worker.submit {}.get(15, java.util.concurrent.TimeUnit.SECONDS)
            shadowOf(Looper.getMainLooper()).idle()
            panel.sizePanel()
            panel.tree().first { it.isShown && it.contentDescription == "你" }.performClick()
            assertEquals(listOf("你"), results)
            assertFalse(session.composing)
            session.close()
            val stroke = ImeStrokePanel(activity, ImePalette.resolve(false), View(activity), false, {}, {}, {})
            panel.sizePanel()
            val keyboardHeight = panel.height
            activity.setContentView(stroke); stroke.sizePanel()
            assertEquals(keyboardHeight, stroke.height)
            val labels = stroke.tree().filterIsInstance<TextView>().map { it.text.toString().substringAfter('\n') }
            assertTrue(labels.containsAll(listOf("一", "丨", "丿", "丶", "乙", "？", "语音")))
            val repo = StrokeInputRepository(activity)
            try {
                assertTrue("你" in repo.fallbackCandidates("psp*spn"))
                assertTrue("好" in repo.fallbackCandidates("zphzsh"))
            } finally { repo.shutdown() }
        }
    }
}
