package com.openless.app

import android.app.Activity
import android.os.Looper
import android.view.MotionEvent
import android.view.View
import org.junit.Assert.*
import org.junit.Assume.assumeTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import java.util.concurrent.TimeUnit

/** Real panel/touch arbiter/candidate strip/session/JNI actor and transactional editor port.
 * Rime rows are deterministic fixtures: this test does not claim on-device asset coverage.
 * Run with IME_LIVE_JNI_LIBRARY pointing at the pinned PR #1544 host JNI shim.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = android.app.Application::class)
class ImeChineseTypingP0Test {
    @Test fun physicalNihaoTapsShowCandidateAndCandidateTapCommitsExactlyOnce() {
        val library = System.getenv("IME_LIVE_JNI_LIBRARY")
        assumeTrue("Requires PR #1544 host JNI", !library.isNullOrEmpty())
        // Robolectric's sandbox cannot share JNI registrations with plain JVM tests.
        val isolated = java.nio.file.Files.createTempFile("ime-panel-", ".so").toFile()
        try {
            java.io.File(requireNotNull(library)).copyTo(isolated, overwrite = true)
            System.load(isolated.absolutePath)
        } finally { isolated.delete() }
        val h = ImeLiveSessionTest.Harness(pinyinRecall = { if (it in listOf("nihao", "ni'hao")) listOf("你好") else emptyList() })
        try {
            Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
                val activity = owner.get()
                val typed = mutableListOf<String>()
                val panel = ImeTypingPanel(activity, ImePalette.resolve(false), View(activity), { action ->
                    if (action is ImeKeyAction.Text) { typed += action.value; h.model.input(action.value) }
                }, {}, { false }, {})
                activity.setContentView(panel)
                panel.renderKeyboard(ImeKeyboardLayer.LETTERS, ImeTypingLanguage.PINYIN, ImeLetterCase.LOWER, "Enter", true)
                fun layout() {
                    panel.measure(View.MeasureSpec.makeMeasureSpec(700, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(400, View.MeasureSpec.EXACTLY))
                    panel.layout(0, 0, 700, 400)
                }
                layout()
                fun tap(view: View, parent: View, x: Float, y: Float) {
                    val down = android.os.SystemClock.uptimeMillis()
                    for (action in listOf(MotionEvent.ACTION_DOWN, MotionEvent.ACTION_UP)) {
                        MotionEvent.obtain(down, down + if (action == MotionEvent.ACTION_UP) 40 else 0, action, x, y, 0).also {
                            assertTrue("Touch must be handled: ${view.tag}", parent.dispatchTouchEvent(it)); it.recycle()
                        }
                    }
                }
                for (id in listOf("letters_r3_c6", "letters_r1_c8", "letters_r2_c6", "letters_r2_c1", "letters_r1_c9")) {
                    val key = requireNotNull(panel.findViewWithTag<View>("ime-key-$id"))
                    tap(key, key.parent as View, (key.left + key.right) / 2f, (key.top + key.bottom) / 2f)
                }
                assertEquals(listOf("n", "i", "h", "a", "o"), typed)
                val rows = h.settledView { it.first == "nihao" && it.second.any { row -> row.text == "你好" } }.second
                val index = rows.indexOfFirst { it.text == "你好" }
                panel.submitCandidates(rows.map { row -> ImeTypingPanel.Candidate(row.text, { h.model.choose(row) }) }, "nihao", displayFrame = true)
                shadowOf(Looper.getMainLooper()).idle()
                layout()
                val candidate = requireNotNull(panel.findViewWithTag<View>("ime-cand-$index"))
                tap(candidate, candidate, candidate.width / 2f, candidate.height / 2f)
                shadowOf(Looper.getMainLooper()).idle()
                h.await { h.editor.writes == 1 && it.first.isEmpty() }
                assertEquals("你好", h.editor.text)
                assertEquals(1, h.editor.writes)
                assertFalse(h.model.blocked)
            }
        } finally { h.model.close().get(5, TimeUnit.SECONDS) }
    }
}
