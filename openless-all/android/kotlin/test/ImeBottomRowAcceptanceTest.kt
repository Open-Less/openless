package com.openless.app

import android.content.Context
import android.graphics.Rect
import android.graphics.Region
import android.view.Gravity
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import android.widget.FrameLayout
import android.widget.TextView
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [28])
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class ImeBottomRowAcceptanceTest {
    private val context: Context get() = RuntimeEnvironment.getApplication()
    private fun descendants(view: View): List<View> = listOf(view) +
        if (view is ViewGroup) (0 until view.childCount).flatMap { descendants(view.getChildAt(it)) } else emptyList()

    @Test fun reusedChineseGridRefreshesLegendsAndLowersPunctuationInk() {
        val panel = ImeTypingPanel(context, ImePalette.resolve(false), View(context), {}, {}, { false }, {})
        fun render(mode: String) {
            panel.renderKeyboard(ImeKeyboardLayer.LETTERS, ImeTypingLanguage.PINYIN, ImeLetterCase.LOWER, "Enter", false, mode)
            panel.measure(View.MeasureSpec.makeMeasureSpec(1080, View.MeasureSpec.EXACTLY),
                View.MeasureSpec.makeMeasureSpec(840, View.MeasureSpec.EXACTLY))
            panel.layout(0, 0, 1080, 840)
        }
        render("wubi")
        val q = panel.findViewWithTag<View>("ime-key-letters_r1_c1")
        assertTrue(q.contentDescription.endsWith("金儿"))
        render("pinyin26")
        assertSame(q, panel.findViewWithTag<View>("ime-key-letters_r1_c1"))
        assertFalse(q.contentDescription.contains("金儿"))
        context.getSharedPreferences("openless_ime_ui", 0).edit().putString("ime_keyboard_choice", "pinyin26").commit()
        panel.showLocalChinese("wubi", emptyList()) {}
        val cap = android.graphics.Bitmap.createBitmap(q.width, q.height, android.graphics.Bitmap.Config.ARGB_8888)
        q.draw(android.graphics.Canvas(cap))
        assertEquals("1", q.javaClass.getDeclaredField("fittedSecondary").apply { isAccessible = true }.get(q))
        val a = panel.findViewWithTag<View>("ime-key-letters_r2_c1")
        assertEquals(16f * (q.parent as View).height / 628f, (a.top - q.bottom).toFloat(), 1f)
        for (id in listOf("bottom_comma", "bottom_period")) {
            val key = panel.findViewWithTag<View>("ime-key-$id")
            val pixels = android.graphics.Bitmap.createBitmap(key.width, key.height, android.graphics.Bitmap.Config.ARGB_8888)
            key.draw(android.graphics.Canvas(pixels))
            val ink = Rect()
            for (y in key.height / 5 until key.height * 4 / 5) for (x in key.width / 6 until key.width * 5 / 6) {
                if (android.graphics.Color.red(pixels.getPixel(x, y)) < 128) ink.union(x, y, x + 1, y + 1)
            }
            assertFalse("$id has no ink", ink.isEmpty)
            assertEquals("$id x $ink", key.width / 2f, ink.exactCenterX(), 1f)
            assertEquals("$id y $ink", key.height / 2f + 4f * key.resources.displayMetrics.density, ink.exactCenterY(), 1f)
        }
    }

    @Test fun everyKeyIncludingLowerEdgesOfBottomRowIsTouchableWithOffsetWindowAndSpacer() {
        for (language in ImeTypingLanguage.entries) {
            context.resources.displayMetrics.apply { widthPixels = 1080; heightPixels = 2340 }
            val actions = mutableListOf<ImeKeyAction>()
            val panel = ImeTypingPanel(context, ImePalette.resolve(false), View(context),
                { actions += it }, {}, { false }, {})
            panel.renderKeyboard(ImeKeyboardLayer.LETTERS, language, ImeLetterCase.LOWER, "Enter", false)
            val content = android.widget.LinearLayout(context).apply {
                orientation = android.widget.LinearLayout.VERTICAL
                addView(panel, ViewGroup.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 840))
            }
            val shell = ImeFlexShell(context, content)
            val host = ImeSurfaceHost(context).apply { render(shell, null) }
            val root = FrameLayout(context).apply {
                addView(host, FrameLayout.LayoutParams(1080, 960).apply { topMargin = 320 })
            }
            val activity = org.robolectric.Robolectric.buildActivity(android.app.Activity::class.java).setup().get()
            activity.setContentView(root)
            root.measure(View.MeasureSpec.makeMeasureSpec(1080, View.MeasureSpec.EXACTLY),
                View.MeasureSpec.makeMeasureSpec(1600, View.MeasureSpec.EXACTLY))
            root.layout(0, 0, 1080, 1600)
            // Simulate an OEM's consumed/zero insets with an explicitly reserved spacer.
            host.setPadding(0, 0, 0, 120)
            host.layout(0, 320, 1080, 320 + host.measuredHeight + 120)
            val location = IntArray(2)
            host.getLocationInWindow(location)
            val region = Region(0, 0, 1080, 3000)
            ImeGestureInsets.clipTouchableRegion(region, host)
            val keys = descendants(panel).filter { it.tag?.toString()?.startsWith("ime-key-") == true }
            assertTrue(keys.size >= 30)
            for (key in keys) {
                val bounds = Rect(0, 0, key.width, key.height)
                host.offsetDescendantRectToMyCoords(key, bounds)
                bounds.offset(location[0], location[1])
                assertTrue("${key.tag}: $bounds / $region", region.contains(bounds.centerX(), bounds.bottom - 1))
                val local = Rect(0, 0, key.width, key.height)
                host.offsetDescendantRectToMyCoords(key, local)
                for (fraction in listOf(.1f, .5f, .9f)) {
                    val before = actions.size
                    val time = android.os.SystemClock.uptimeMillis()
                    for (action in listOf(MotionEvent.ACTION_DOWN, MotionEvent.ACTION_UP)) {
                        val event = MotionEvent.obtain(time, time + 10, action, local.exactCenterX(), local.top + local.height() * fraction, 0)
                        try { assertTrue("${key.tag} touch", host.dispatchTouchEvent(event)) } finally { event.recycle() }
                    }
                    assertEquals("${key.tag} must dispatch exactly once", before + 1, actions.size)
                }
            }
            val bottom = location[1] + host.height - host.paddingBottom
            assertTrue(region.contains(500, bottom - 1))
            for (y in bottom until location[1] + host.height) assertFalse(region.contains(500, y))
            activity.finish()
        }
    }

    @Test fun symbolAndNumberKeysDispatchDistinctActionsAndRenderSeparatePanels() {
        val actions = mutableListOf<ImeKeyAction>()
        val panel = ImeTypingPanel(context, ImePalette.resolve(false), View(context),
            { actions += it }, {}, { false }, {})
        fun render(layer: ImeKeyboardLayer) {
            panel.renderKeyboard(layer, ImeTypingLanguage.PINYIN, ImeLetterCase.LOWER, "Enter", false)
            panel.measure(View.MeasureSpec.makeMeasureSpec(1080, View.MeasureSpec.EXACTLY),
                View.MeasureSpec.makeMeasureSpec(960, View.MeasureSpec.EXACTLY))
            panel.layout(0, 0, 1080, 960)
        }
        render(ImeKeyboardLayer.LETTERS)
        val keys = listOf("mode_symbols", "mode_numbers", "bottom_comma", "space", "bottom_period")
            .map { panel.findViewWithTag<View>("ime-key-$it") }
        assertTrue(keys.zipWithNext().all { (left, right) -> left.left < right.left })
        keys[0].performClick()
        assertEquals(listOf(ImeKeyAction.ToggleSymbols), actions)
        render(ImeKeyboardLayer.SYMBOLS)
        assertNotNull(panel.findViewWithTag<View>("ime-key-symbol_category_0"))
        assertNull(panel.findViewWithTag<View>("ime-key-number_1"))
        render(ImeKeyboardLayer.LETTERS)
        panel.findViewWithTag<View>("ime-key-mode_numbers").performClick()
        assertEquals(listOf(ImeKeyAction.ToggleSymbols, ImeKeyAction.ToggleNumbers), actions)
        render(ImeKeyboardLayer.NUMBERS)
        for (digit in 0..9) assertNotNull(panel.findViewWithTag<View>("ime-key-number_$digit"))
        assertNull(panel.findViewWithTag<View>("ime-key-symbol_category_0"))
        // Tools are unrelated to layer rendering and remain unallocated until opened.
        assertNull(panel.findViewWithTag<ImeToolPager>("ime-tool-pager"))
    }

    @Test fun localizedPeriodIsImmediatelyRightOfSpace() {
        for (language in ImeTypingLanguage.entries) {
            val row = ImeKeyboardLayouts.rows(ImeKeyboardLayer.LETTERS, language, ImeLetterCase.LOWER, "Enter").last()
            val period = row[row.indexOfFirst { it.action == ImeKeyAction.Space } + 1]
            val glyph = if (language == ImeTypingLanguage.PINYIN) "。" else "."
            assertEquals("bottom_period", period.id)
            assertEquals(glyph, period.label)
            assertEquals(ImeKeyAction.Text(glyph), period.action)
        }
    }

    @Test fun firstCandidateKeepsBreathingRoomForInitialReuseAndClipboardTransitions() {
        val panel = ImeTypingPanel(context, ImePalette.resolve(false), View(context), {}, {}, { false }, {})
        fun verify(word: String) {
            panel.submitCandidates(listOf(ImeTypingPanel.Candidate(word, {})), null)
            panel.measure(View.MeasureSpec.makeMeasureSpec(1080, View.MeasureSpec.EXACTLY),
                View.MeasureSpec.makeMeasureSpec(960, View.MeasureSpec.EXACTLY))
            panel.layout(0, 0, 1080, 960)
            val first = panel.findViewWithTag<TextView>("ime-cand-0")
            val rect = Rect(0, 0, first.width, first.height)
            panel.offsetDescendantRectToMyCoords(first, rect)
            assertTrue(rect.left + first.totalPaddingLeft > 0)
            assertTrue(first.totalPaddingLeft > 0)
            assertNotNull(first.background)
            assertEquals(Gravity.CENTER_HORIZONTAL, first.gravity and Gravity.HORIZONTAL_GRAVITY_MASK)
            assertEquals(0, (panel.findViewWithTag<View>("ime-candidate-strip").layoutParams as FrameLayout.LayoutParams).marginStart)
        }
        verify("你"); verify("你好"); verify("你好")
        panel.submitCandidates(emptyList(), null)
        panel.setClipboardSuggestion("粘贴", {}, {})
        verify("世界")
    }
}
