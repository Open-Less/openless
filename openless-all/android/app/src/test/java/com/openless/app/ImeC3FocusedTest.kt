package com.openless.app

import android.app.Activity
import android.app.Application
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Rect
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import android.widget.TextView
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

@RunWith(RobolectricTestRunner::class)
@Config(sdk=[29], application=Application::class, manifest=Config.NONE)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class ImeC3FocusedTest {
    private fun fixture(test: (Activity, ImeKeyboardHeader) -> Unit) {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c = owner.get()
            c.getSharedPreferences("openless_ime_ui", 0).edit().clear().apply()
            test(c, ImeKeyboardHeader(c, ImePalette.resolve(false), View(c), null, {}, {}, {}, {}))
        }
    }
    private fun layout(v: View, width: Int = 1080, height: Int = 900) {
        v.measure(View.MeasureSpec.makeMeasureSpec(width, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(height, View.MeasureSpec.EXACTLY))
        v.layout(0, 0, width, height)
    }
    private fun touch(v: View, action: Int, x: Float, y: Float) {
        val event = MotionEvent.obtain(0, 10, action, x, y, 0)
        v.dispatchTouchEvent(event); event.recycle()
    }
    @Test fun legacyVoiceIsFilteredAndCancelDiscardsWithoutWriting() = fixture { c, header ->
        val prefs = c.getSharedPreferences("openless_ime_ui", 0)
        prefs.edit().putString("ime_toolbar_order", "voice,settings,voice,translation").apply()
        val original = prefs.all.toMap()
        val panel = ImeTypingPanel(c, ImePalette.resolve(false), header, {}, {}, { false }, {})
        c.setContentView(panel); panel.openTool("customize"); layout(panel)
        assertNull(header.findViewWithTag<View>("ime-toolbar-voice"))
        assertNull(panel.findViewWithTag<View>("ime-toolbar-option-voice"))
        assertTrue(panel.findViewWithTag<View>("ime-toolbar-editor-cancel").right < panel.findViewWithTag<View>("ime-toolbar-editor-done").left)
        panel.findViewWithTag<View>("ime-toolbar-delete-settings").performClick()
        panel.findViewWithTag<View>("ime-toolbar-option-clipboard").performClick()
        panel.findViewWithTag<View>("ime-toolbar-editor-cancel").performClick()
        assertNull(panel.findViewWithTag<View>("ime-toolbar-editor"))
        assertEquals(original, prefs.all)
        assertTrue(header.findViewWithTag<View>("ime-toolbar-settings").isShown)
    }
    @Test fun everyPinnedIconMatchesTheRuntimeInk() = fixture { c, header ->
        val prefs = c.getSharedPreferences("openless_ime_ui", 0)
        fun ink(v: View): List<Int> {
            v.background = null
            layout(v, 90, 90)
            val image = Bitmap.createBitmap(90, 90, Bitmap.Config.ARGB_8888)
            v.draw(Canvas(image))
            return List(8100) { image.getPixel(it % 90, it / 90) ushr 24 }
        }
        for (id in ImeToolbarConfig.labels.keys) {
            prefs.edit().putString("ime_toolbar_order", id).putString("ime_toolbar_hidden", "").apply()
            header.refreshToolbar()
            val editor = ImeToolbarEditor(c, ImePalette.resolve(false), prefs) {}
            val slot = editor.findViewWithTag<ViewGroup>("ime-toolbar-slot-$id")
            val preview = slot.getChildAt(0)
            val actual = ink(header.findViewWithTag("ime-toolbar-$id"))
            assertTrue(id, actual.any { it > 0 })
            assertTrue("$id preview differs from runtime", actual == ink(preview))
        }
    }
    @Test fun symbolsLeaveAnUnobstructedBackTargetAlongsideClipboardSuggestion() = fixture { c, header ->
        val actions = mutableListOf<ImeKeyAction>()
        val panel = ImeTypingPanel(c, ImePalette.resolve(false), header, { actions += it }, {}, { false }, {})
        c.setContentView(android.widget.FrameLayout(c).apply {
            addView(panel, android.widget.FrameLayout.LayoutParams(1080, 900))
        })
        panel.setClipboardSuggestion("copy", {}, {})
        panel.renderKeyboard(ImeKeyboardLayer.SYMBOLS, ImeTypingLanguage.PINYIN, ImeLetterCase.LOWER, "Enter", false)
        imePresentationFrame(); layout(panel)
        // Quick symbols use the ordinary toolbar; the return key lives in the bottom row.
        assertTrue(header.findViewWithTag<View>("ime-toolbar-more").isShown)
        assertFalse(header.findViewWithTag<View>("ime-toolbar-fixed-slots").isShown)
        assertTrue(header.findViewWithTag<View>("ime-toolbar-clipboard-capsule").isShown)
        val first = panel.findViewWithTag<View>("ime-key-symbol_quick_0_0")
        assertTrue(first.isShown && first.left < panel.width / 6)
        val close = panel.findViewWithTag<View>("ime-key-symbol_return")
        assertTrue(close.isShown)
        assertEquals("返回字母键盘", close.contentDescription)
        val bounds = Rect(0, 0, close.width, close.height)
        panel.offsetDescendantRectToMyCoords(close, bounds)
        assertTrue(!bounds.isEmpty && bounds.left < panel.width / 6 && bounds.bottom <= panel.height)
        touch(panel, MotionEvent.ACTION_DOWN, bounds.exactCenterX(), bounds.exactCenterY())
        touch(panel, MotionEvent.ACTION_UP, bounds.exactCenterX(), bounds.exactCenterY())
        imePresentationFrame()
        assertEquals(listOf(ImeKeyAction.ToggleNumbers), actions)
    }
    @Test fun expandedPinyinDragMovesBeforeReleaseReversesAndClampsWithoutTapOnUp() = fixture { c, header ->
        val moves = mutableListOf<Int>()
        val panel = ImeTypingPanel(c, ImePalette.resolve(false), header, {}, {}, { false }, {}, onPreeditCursor = { moves.add(it) })
        c.setContentView(panel)
        panel.renderKeyboard(ImeKeyboardLayer.LETTERS, ImeTypingLanguage.PINYIN, ImeLetterCase.LOWER, "Enter", false)
        panel.submitCandidates(emptyList(), "nihao", formatted = "ni hao"); imePresentationFrame(); layout(panel)
        val label = panel.findViewWithTag<TextView>("ime-cand-preedit")
        label.performClick(); panel.setDraftCursor(3); layout(panel); moves.clear()
        val step = maxOf(label.paint.measureText("n"), 8f * label.resources.displayMetrics.density)
        fun send(action: Int, steps: Float) = touch(label.parent as View, action, 300f + steps * step, label.height / 2f)
        send(MotionEvent.ACTION_DOWN, 0f); send(MotionEvent.ACTION_MOVE, -2.2f)
        assertEquals(listOf(1), moves)
        send(MotionEvent.ACTION_MOVE, -8f); send(MotionEvent.ACTION_MOVE, 4f)
        send(MotionEvent.ACTION_UP, 4f)
        assertEquals(listOf(1, 0, 5), moves)
        send(MotionEvent.ACTION_DOWN, 0f); send(MotionEvent.ACTION_CANCEL, 0f); send(MotionEvent.ACTION_UP, -4f)
        assertEquals(3, moves.size)
    }
}
