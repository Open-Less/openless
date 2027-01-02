package com.openless.app

import android.app.Activity
import android.app.Application
import android.graphics.Rect
import android.inputmethodservice.InputMethodService
import android.view.View
import android.widget.FrameLayout
import android.widget.TextView
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], application = Application::class, manifest = Config.NONE, qualifiers = "w1080dp-h1920dp")
class ImeTransparentPinyinVoicePolishTest {
    private fun layout(v: View, w: Int = 1080, h: Int = 1200) {
        v.measure(View.MeasureSpec.makeMeasureSpec(w, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(h, View.MeasureSpec.EXACTLY))
        v.layout(0, 0, w, h)
    }
    private fun field(service: OpenLessImeService, name: String, value: Any) {
        OpenLessImeService::class.java.getDeclaredField(name).apply { isAccessible = true }.set(service, value)
    }

    @Test fun narrowPageUsesOnlyCompleteVisibleWordsAndMatchingShortcuts() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val bar = HardwareCandidateBar(owner.get())
            owner.get().setContentView(bar)
            val selected = mutableListOf<Int>()
            bar.submit("abc", (1..10).map { n -> ImeTypingPanel.Candidate("完整候选", { selected += n }) }, null)
            bar.show(true)
            val row = bar.getChildAt(2) as android.view.ViewGroup
            val lines = row.getChildAt(0) as android.view.ViewGroup
            val paint = (row.getChildAt(1) as TextView).paint
            val density = bar.resources.displayMetrics.density
            val cell = kotlin.math.ceil(paint.measureText("完整候选¹")).toInt() + 2 * (4 * density).toInt() + 2
            layout(bar, (42 * density).toInt() + 3 * cell + 2, (112 * density).toInt())
            val line = lines.getChildAt(0) as android.view.ViewGroup
            assertEquals(3, line.childCount)
            assertTrue(line.getChildAt(2).right <= lines.width)
            assertEquals(0, lines.scrollX)
            bar.handleKey(android.view.KeyEvent.KEYCODE_4)
            assertTrue(selected.isEmpty())
            bar.handleKey(android.view.KeyEvent.KEYCODE_EQUALS)
            bar.handleKey(android.view.KeyEvent.KEYCODE_1)
            assertEquals(listOf(4), selected)
            val longWord = "完整候选词不能截断".repeat(4)
            bar.submit("long", List(6) { ImeTypingPanel.Candidate(longWord, {}) }, null)
            val twoCells = 2 * (kotlin.math.ceil(paint.measureText(longWord + "¹")).toInt() + 2 * (4 * density).toInt() + 2)
            layout(bar, (42 * density).toInt() + twoCells, (112 * density).toInt())
            val compressed = lines.getChildAt(0) as android.view.ViewGroup
            assertEquals(3, compressed.childCount)
            for (i in 0..2) {
                val word = compressed.getChildAt(i) as TextView
                assertTrue(word.right <= lines.width)
                // jgrid: no textScaleX squeeze (scaleX==1); font may floor at dp9 and still overflow the cell, but the full label stays (END ellipsize only clips overflow, text intact)
                assertEquals(1f, word.textScaleX, 0.001f)
                assertTrue(word.text.toString().startsWith(longWord))
                assertEquals(longWord + "¹²³"[i], word.text.toString())
            }
        }
    }

    @Test fun physicalInputReplacesSoftPanelAndPagesWithTheDisplayedNumbers() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val service = Robolectric.buildService(OpenLessImeService::class.java).get()
            val panel = ImeTypingPanel(service, ImePalette.resolve(false), View(service), {}, {}, { false }, {})
            panel.renderKeyboard(ImeKeyboardLayer.LETTERS, ImeTypingLanguage.PINYIN, ImeLetterCase.LOWER, "Enter", false)
            field(service, "typingPanel", panel)
            field(service, "physicalInput", true)
            // The hardware strip requires both explicit opt-in and a non-sensitive editor.
            assertFalse(service.compactHardwarePanel())
            service.getSharedPreferences("openless_ime_ui", 0).edit().putBoolean(ImeHardwarePreferences.ENABLED, true).apply()
            assertFalse(service.compactHardwarePanel())
            android.inputmethodservice.InputMethodService::class.java.getDeclaredField("mInputEditorInfo")
                .apply { isAccessible = true }.set(service, android.view.inputmethod.EditorInfo().apply {
                    inputType = android.text.InputType.TYPE_CLASS_TEXT
                })
            val selected = mutableListOf<Int>()
            val items = (1..12).map { n -> ImeTypingPanel.Candidate("词$n", { selected += n }) }
            panel.submitCandidates(items, "nihao", displayFrame = true, formatted = "ni hao")
            val shell = OpenLessImeService::class.java.getDeclaredMethod("applyKeyboardRaise", View::class.java)
                .apply { isAccessible = true }.invoke(service, panel) as ImeFlexShell
            owner.get().setContentView(shell)
            layout(shell)
            val bar = panel.hardwareBar
            assertTrue(bar.isShown)
            assertFalse(panel.isShown)
            assertFalse(panel.preeditHeadroom.isShown)
            val tools = bar.getChildAt(0) as android.view.ViewGroup
            val header = bar.getChildAt(1) as android.view.ViewGroup
            assertTrue(tools.isShown)
            assertEquals("ni'hao", (header.getChildAt(0) as TextView).text.toString())
            assertNotNull(header.getChildAt(0).background)
            val row = bar.getChildAt(2) as android.view.ViewGroup
            val lines = row.getChildAt(0) as android.view.ViewGroup
            val words = lines.getChildAt(0) as android.view.ViewGroup
            assertEquals(5, words.childCount)
            assertNotNull(words.getChildAt(0).background)
            assertNull(words.getChildAt(1).background)
            assertEquals("词5⁵", (words.getChildAt(4) as TextView).text.toString())
            assertEquals("∨", (row.getChildAt(1) as TextView).text.toString())
            row.getChildAt(1).performClick()
            layout(shell)
            assertEquals("∧", (row.getChildAt(1) as TextView).text.toString())
            assertEquals(4, lines.childCount)
            fun first(line: Int) = (lines.getChildAt(line) as android.view.ViewGroup).getChildAt(0) as TextView
            assertEquals("词1¹", first(0).text.toString())
            assertEquals("词6", first(1).text.toString())
            row.getChildAt(1).performClick()
            layout(shell)
            assertEquals(1, lines.childCount)
            assertEquals("∨", (row.getChildAt(1) as TextView).text.toString())
            assertTrue(bar.handleKey(android.view.KeyEvent.KEYCODE_EQUALS))
            assertEquals("词6¹", first(0).text.toString())
            assertTrue(panel.handleHardwareCandidateKey(android.view.KeyEvent.KEYCODE_2))
            assertTrue(bar.handleKey(android.view.KeyEvent.KEYCODE_MINUS))
            first(0).performClick()
            assertEquals(listOf(7, 1), selected)
            bar.submit("ni", listOf(items.first().copy(identity = ImeCandidateIdentity("词1", "l2", "1", 1))), null)
            assertEquals("0 词1", (header.getChildAt(2) as TextView).text.toString())
            assertTrue(bar.handleKey(android.view.KeyEvent.KEYCODE_0))
            assertEquals(listOf(7, 1, 1), selected)
            bar.submit("", items, null)
            layout(shell)
            assertTrue(tools.isShown)
            assertTrue((0..3).all { tools.getChildAt(it) is HardwareToolIcon })
            assertEquals(listOf("切回软键盘", "拼音，切换英文", "语音", "表情"), (0..3).map { tools.getChildAt(it).contentDescription })
            tools.getChildAt(3).performClick()
            layout(shell)
            assertTrue(tools.isShown)
            assertTrue(bar.findViewWithTag<View>("ime-hardware-emoji").isShown)
            tools.getChildAt(3).performClick()
            layout(shell)
            assertFalse(bar.hasAccessory)
            assertFalse(header.isShown)
            assertFalse(row.isShown)
            assertFalse(bar.handleKey(android.view.KeyEvent.KEYCODE_SPACE))
            field(service, "physicalInput", false)
            shell.requestLayout()
            layout(shell)
            assertFalse(bar.isShown)
            assertTrue(panel.isShown)
        }
    }

    @Test fun actualServiceInsetsAdmit120pxCapsuleButNever500pxTransparentSpace() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val service = Robolectric.buildService(OpenLessImeService::class.java).get()
            for (name in listOf("mInputFrame", "mCandidatesFrame")) InputMethodService::class.java.getDeclaredField(name).apply { isAccessible = true }.set(service, FrameLayout(service))
            val panel = ImeTypingPanel(service, ImePalette.resolve(false), View(service), {}, {}, { false }, {})
            panel.renderKeyboard(ImeKeyboardLayer.LETTERS, ImeTypingLanguage.PINYIN, ImeLetterCase.LOWER, "Enter", false)
            field(service, "typingPanel", panel)
            panel.submitCandidates(emptyList(), "ni", displayFrame = true)
            val shell = OpenLessImeService::class.java.getDeclaredMethod("applyKeyboardRaise", View::class.java).apply { isAccessible = true }.invoke(service, panel) as ImeFlexShell
            val host = ImeSurfaceHost(service).apply { render(shell, null) }
            field(service, "surfaceHost", host)
            owner.get().setContentView(host); layout(host)
            // Real IME windows sit low on screen. Emulate a nonzero window origin:
            // old code subtracted this from ROOT-local global rectangles, leaving the
            // full-width headroom admitted even though zero-origin fixtures passed.
            val attachInfo = View::class.java.getDeclaredField("mAttachInfo").apply { isAccessible = true }.get(host)
            org.robolectric.util.ReflectionHelpers.setField(attachInfo, "mWindowTop", 700)
            val head = panel.preeditHeadroom
            val pill = head.findViewWithTag<View>("ime-preedit-pill")
            // Exact requested fixture, independently of font metrics/density.
            pill.layout(0, head.height - 32, 120, head.height)
            val origin = IntArray(2); pill.getLocationInWindow(origin)
            val screen = IntArray(2); pill.getLocationOnScreen(screen)
            assertEquals(700, screen[1] - origin[1])
            val pinyinY = origin[1] + 16
            val insets = InputMethodService.Insets(); service.onComputeInsets(insets)
            assertEquals(1080, host.width); assertEquals(120, pill.width)
            assertEquals(InputMethodService.Insets.TOUCHABLE_INSETS_REGION, insets.touchableInsets)
            assertTrue(insets.touchableRegion.contains(60, pinyinY))
            assertFalse(insets.touchableRegion.contains(500, pinyinY))
            val body = ImeVisibleGeometry.inWindow(panel.findViewWithTag<View>("ime-keyboard-body"))!!
            assertTrue(insets.touchableRegion.contains(body.centerX(), body.centerY()))
            val exactPill = ImeVisibleGeometry.inWindow(pill)!!
            for (x in 0 until 1080) assertEquals("x=$x y=$pinyinY", exactPill.contains(x, pinyinY), insets.touchableRegion.contains(x, pinyinY))
            assertNull(head.background); assertFalse(head.isClickable); assertFalse(head.isFocusable)
            // A full-width status label must never silently re-admit the transparent band.
            val status = head.findViewWithTag<View>("ime-input-status")
            status.visibility = View.VISIBLE; status.layout(0, 0, 1080, head.height)
            service.onComputeInsets(insets)
            assertFalse(insets.touchableRegion.contains(500, pinyinY))
            val headOrigin = IntArray(2); head.getLocationInWindow(headOrigin)
            assertEquals(headOrigin[1] + head.height, insets.contentTopInsets)
        }
    }

    @Test fun rootCoordinatesAreTranslatedToWindowNotMistakenForScreen() {
        val context = org.robolectric.RuntimeEnvironment.getApplication()
        val root = object : FrameLayout(context) {
            override fun getLocationInWindow(location: IntArray) { location[0] = 13; location[1] = 240 }
            override fun getLocationOnScreen(location: IntArray) { location[0] = 93; location[1] = 640 }
        }
        // Synthetic detached root supplies independent window/screen origins.
        val child = object : View(context) { override fun isShown() = visibility == View.VISIBLE }
        root.addView(child, FrameLayout.LayoutParams(120, 32).apply { leftMargin = 20; topMargin = 30 })
        layout(root, 1080, 600)
        assertEquals(Rect(33, 270, 153, 302), ImeVisibleGeometry.inWindow(child))
        assertEquals(Rect(113, 670, 233, 702), ImeVisibleGeometry.onScreen(child))
        child.visibility = View.GONE
        assertNull(ImeVisibleGeometry.inWindow(child))
    }

    @Test fun expandedPinyinHasOnlyTextEditorAndNoTrailingButtons() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c = owner.get()
            val panel = ImeTypingPanel(c, ImePalette.resolve(false), View(c), {}, {}, { false }, {})
            owner.get().setContentView(panel)
            panel.submitCandidates(emptyList(), "nihaoshijie", displayFrame = true)
            panel.findViewWithTag<View>("ime-cand-preedit").performClick(); layout(panel)
            for (i in 0..3) assertNull(panel.findViewWithTag<View>("ime-preedit-action-$i"))
            assertEquals(View.GONE, panel.findViewWithTag<View>("ime-preedit-clear").visibility)
            val pill = panel.findViewWithTag<android.view.ViewGroup>("ime-preedit-pill")
            val scroll = pill.getChildAt(0)
            assertEquals(pill.width - pill.paddingLeft - pill.paddingRight, scroll.width)
        }
    }

    @Test fun allVoiceActionsUseExactVisibleRectsIncludingScaledHighlightAndGutters() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val row = ImeVoiceTargetRow(owner.get(), ImePalette.resolve(false), false)
            owner.get().setContentView(row); layout(row, 1080, 106)
            val slide = ImeVoiceSlide(); slide.start(600f)
            for (i in 0..2) {
                val expected = ImeVoiceSlide.Target.entries[i + 1]
                row.select(expected)
                val rects = row.visibleTargetRects()
                val rect = rects[i]
                assertEquals(expected, slide.moveInVisibleTargets(rect.exactCenterX(), rect.exactCenterY(), rects))
                assertEquals(expected, slide.moveInVisibleTargets(rect.left.toFloat(), rect.top.toFloat(), rects))
                assertEquals(ImeVoiceSlide.Target.NORMAL, slide.moveInVisibleTargets(rect.right.toFloat(), rect.centerY().toFloat(), rects))
                assertEquals(ImeVoiceSlide.Target.NORMAL, slide.moveInVisibleTargets(rect.centerX().toFloat(), rect.bottom.toFloat(), rects))
                val child = row.getChildAt(i) as TextView
                assertTrue(child.isSelected); assertEquals(listOf("润色", "取消", "翻译")[i], child.text.toString())
                assertNull(row.background)
            }
            assertEquals(ImeVoiceSlide.Target.NORMAL, slide.moveInVisibleTargets(500f, 700f, row.visibleTargetRects()))
            assertEquals(ImeVoiceSlide.Target.NORMAL, slide.finish())
        }
    }

    @Test fun reducedMotionKeepsTargetsUnscaledButSelected() {
        val c = org.robolectric.RuntimeEnvironment.getApplication()
        android.provider.Settings.Global.putFloat(c.contentResolver, android.provider.Settings.Global.ANIMATOR_DURATION_SCALE, 0f)
        val scale = android.animation.ValueAnimator::class.java.getDeclaredMethod("setDurationScale", Float::class.javaPrimitiveType)
        scale.invoke(null, 0f)
        try {
            val row = ImeVoiceTargetRow(c, ImePalette.resolve(false), false)
            row.select(ImeVoiceSlide.Target.POLISH)
            assertEquals(1f, row.getChildAt(0).scaleX, 0f)
            assertTrue(row.getChildAt(0).isSelected)
        } finally {
            scale.invoke(null, 1f)
            android.provider.Settings.Global.putFloat(c.contentResolver, android.provider.Settings.Global.ANIMATOR_DURATION_SCALE, 1f)
        }
    }
}
