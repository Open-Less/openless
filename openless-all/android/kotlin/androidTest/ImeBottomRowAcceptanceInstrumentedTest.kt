package com.openless.app

import android.graphics.Rect
import android.graphics.Region
import android.view.Gravity
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import android.widget.LinearLayout
import android.widget.TextView
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class ImeBottomRowAcceptanceInstrumentedTest {
    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val context get() = instrumentation.targetContext
    private fun descendants(view: View): List<View> = listOf(view) +
        if (view is ViewGroup) (0 until view.childCount).flatMap { descendants(view.getChildAt(it)) } else emptyList()

    @Test fun everyKeyLowerEdgeRemainsInsideTouchableRegionAndDispatches() {
        val activity = instrumentation.startActivitySync(android.content.Intent(context, OpenLessKeyboardSettingsActivity::class.java)
            .putExtra("legacy_keyboard_maintenance", true).addFlags(android.content.Intent.FLAG_ACTIVITY_NEW_TASK))
        try {
        for (language in ImeTypingLanguage.entries) {
            val actions = mutableListOf<ImeKeyAction>()
            lateinit var panel: ImeTypingPanel
            lateinit var host: ImeSurfaceHost
            instrumentation.runOnMainSync {
            panel = ImeTypingPanel(context, ImePalette.resolve(false), View(context), { actions += it }, {}, { false }, {})
            panel.renderKeyboard(ImeKeyboardLayer.LETTERS, language, ImeLetterCase.LOWER, "Enter", false)
            val content = LinearLayout(context).apply {
                orientation = LinearLayout.VERTICAL
                addView(panel, ViewGroup.LayoutParams(-1, 1056))
            }
            val shell = ImeFlexShell(context, content)
            host = ImeSurfaceHost(context).apply { render(shell, null) }
            activity.setContentView(host)
            }
            instrumentation.waitForIdleSync()
            instrumentation.runOnMainSync {
            assertTrue(panel.isAttachedToWindow)
            assertTrue(panel.isShown)
            host.measure(View.MeasureSpec.makeMeasureSpec(1080, View.MeasureSpec.EXACTLY),
                View.MeasureSpec.makeMeasureSpec(1600, View.MeasureSpec.AT_MOST))
            host.layout(0, 0, host.measuredWidth, host.measuredHeight)
            val region = Region(0, 0, 1080, 2340)
            ImeGestureInsets.clipTouchableRegion(region, host)
            val location = IntArray(2); host.getLocationInWindow(location)
            val keys = descendants(panel).filter { it.tag?.toString()?.startsWith("ime-key-") == true }
            assertTrue(keys.size >= 30)
            for (key in keys) {
                val bounds = Rect(0, 0, key.width, key.height)
                host.offsetDescendantRectToMyCoords(key, bounds)
                assertTrue("${key.tag}: $bounds", region.contains(location[0] + bounds.centerX(), location[1] + bounds.bottom - 1))
                for (fraction in listOf(.1f, .5f, .9f)) {
                    val before = actions.size
                    val time = android.os.SystemClock.uptimeMillis()
                    for (action in listOf(MotionEvent.ACTION_DOWN, MotionEvent.ACTION_UP)) {
                        val event = MotionEvent.obtain(time, time + 10, action, bounds.exactCenterX(), bounds.top + bounds.height() * fraction, 0)
                        try { assertTrue(host.dispatchTouchEvent(event)) } finally { event.recycle() }
                    }
                    assertEquals("${key.tag} must dispatch once", before + 1, actions.size)
                }
            }
            val bottom = location[1] + host.height - host.paddingBottom
            for (y in bottom until location[1] + host.height) assertFalse(region.contains(500, y))
            }
        }
        } finally { instrumentation.runOnMainSync { activity.finish() } }
    }

    @Test fun predictionBackspaceOnlyDismissesThenNextDeletesOneEditorCharacter() {
        val activity = instrumentation.startActivitySync(android.content.Intent(context, OpenLessKeyboardSettingsActivity::class.java)
            .putExtra("legacy_keyboard_maintenance", true).addFlags(android.content.Intent.FLAG_ACTIVITY_NEW_TASK))
        lateinit var edit: android.widget.EditText
        lateinit var port: AndroidImeLivePort
        instrumentation.runOnMainSync {
            edit = android.widget.EditText(activity).apply { inputType = android.text.InputType.TYPE_CLASS_TEXT; showSoftInputOnFocus = false }
            activity.setContentView(edit)
            edit.requestFocus()
        }
        instrumentation.waitForIdleSync()
        instrumentation.runOnMainSync {
            assertTrue(edit.isAttachedToWindow)
            assertTrue(edit.hasFocus())
            port = AndroidImeLivePort(requireNotNull(edit.onCreateInputConnection(android.view.inputmethod.EditorInfo())), "8519", { true }, { true })
        }
        val states = java.util.concurrent.LinkedBlockingQueue<Pair<String,List<ImeLiveRow>>>()
        val model = ImeLiveSession(OpenLessNative::nativeImeActorLiveCall, port,
            object : ImeLiveDecoder {
                override fun decode(raw: String) = java.util.concurrent.CompletableFuture.completedFuture(listOf("你好"))
                override fun predict(before: String) = java.util.concurrent.CompletableFuture.completedFuture(if (before == "你好") listOf("世界") else emptyList())
            }, { raw, rows, _ -> states.offer(raw to rows) }, {})
        fun await(predicate: (Pair<String,List<ImeLiveRow>>) -> Boolean): Pair<String,List<ImeLiveRow>> {
            val deadline = System.nanoTime() + java.util.concurrent.TimeUnit.SECONDS.toNanos(30)
            while (System.nanoTime() < deadline) {
                val state = states.poll(100, java.util.concurrent.TimeUnit.MILLISECONDS) ?: continue
                if (predicate(state)) return state
            }
            error("Prediction regression timed out; blocked=${model.blocked}")
        }
        try {
            model.start(org.json.JSONObject().put("dataset", "11").put("replica", "auto")
                .put("asset_dir", java.io.File(context.filesDir, "ime-native-assets-v1").absolutePath).toString()) { OpenLessRime.prepareNativeLexicon(context) }
            await { it.first.isEmpty() }
            model.input("nihao")
            val rows = await { it.first == "nihao" && it.second.any { row -> row.text == "你好" } }.second
            model.choose(rows.first { it.text == "你好" })
            await { it.second.any { row -> row.id == "prediction" && row.text == "世界" } }
            states.clear(); model.backspace()
            await { it.first.isEmpty() && it.second.isEmpty() }
            instrumentation.runOnMainSync { assertEquals("你好", edit.text.toString()) }
            model.backspace()
            val deadline = System.nanoTime() + java.util.concurrent.TimeUnit.SECONDS.toNanos(5)
            var text = ""
            while (System.nanoTime() < deadline) {
                instrumentation.runOnMainSync { text = edit.text.toString() }
                if (text == "你") break
                states.poll(100, java.util.concurrent.TimeUnit.MILLISECONDS)
            }
            assertEquals("你", text)
        } finally {
            model.close().get(10, java.util.concurrent.TimeUnit.SECONDS)
            instrumentation.runOnMainSync { activity.finish() }
        }
    }

    @Test fun periodRightOfSpaceAndCandidateGlyphAtZero() = instrumentation.runOnMainSync {
        for (language in ImeTypingLanguage.entries) {
            val row = ImeKeyboardLayouts.rows(ImeKeyboardLayer.LETTERS, language, ImeLetterCase.LOWER, "Enter").last()
            val period = row[row.indexOfFirst { it.action == ImeKeyAction.Space } + 1]
            assertEquals(ImeKeyAction.Text(if (language == ImeTypingLanguage.PINYIN) "。" else "."), period.action)
        }
        val panel = ImeTypingPanel(context, ImePalette.resolve(false), View(context), {}, {}, { false }, {})
        for (word in listOf("你", "你好", "你好", "世界")) {
            panel.submitCandidates(listOf(ImeTypingPanel.Candidate(word, {})), null)
            panel.measure(View.MeasureSpec.makeMeasureSpec(1080, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(1056, View.MeasureSpec.EXACTLY))
            panel.layout(0, 0, 1080, 1056)
            val candidate = panel.findViewWithTag<TextView>("ime-cand-0")
            val bounds = Rect(0, 0, candidate.width, candidate.height)
            panel.offsetDescendantRectToMyCoords(candidate, bounds)
            assertEquals(0, bounds.left + candidate.totalPaddingLeft)
            assertEquals(Gravity.LEFT, candidate.gravity and Gravity.HORIZONTAL_GRAVITY_MASK)
        }
    }
}
