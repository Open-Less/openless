package com.openless.app

import android.app.Activity
import android.app.Application
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Rect
import android.inputmethodservice.InputMethodService
import android.os.Looper
import android.os.SystemClock
import android.text.InputType
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import android.view.inputmethod.EditorInfo
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.time.Duration

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], application = Application::class, manifest = Config.NONE)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class ImeFunctionKeyRenderTest {
    @Test fun sensitiveAndNoLearningEditorsCannotReadOrWriteTouchOrHardwareEmojiHistory() {
        val service = Robolectric.buildService(OpenLessImeService::class.java).get()
        val prefs = service.getSharedPreferences("openless_ime_ui", 0)
        OpenLessImeService::class.java.getDeclaredField("learningMigrationComplete").apply {
            isAccessible = true; setBoolean(service, true)
        }
        val editor = EditorInfo().apply { inputType = InputType.TYPE_CLASS_TEXT }
        InputMethodService::class.java.getDeclaredField("mInputEditorInfo").apply {
            isAccessible = true; set(service, editor)
        }
        val actions = mutableListOf<ImeKeyAction>()
        val panel = ImeTypingPanel(service, ImePalette.resolve(false), View(service), { actions += it }, {}, { false }, {},
            onLiteral = { true })
        fun description(root: View, label: String): View? {
            if (root.contentDescription == label) return root
            if (root is ViewGroup) for (i in 0 until root.childCount) {
                description(root.getChildAt(i), label)?.let { return it }
            }
            return null
        }
        for (hardware in listOf(false, true)) for (mode in listOf("password", "no-learning", "normal")) {
            editor.inputType = InputType.TYPE_CLASS_TEXT or if (mode == "password") InputType.TYPE_TEXT_VARIATION_PASSWORD else 0
            editor.imeOptions = if (mode == "no-learning") EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING else 0
            prefs.edit().putString("ime_kaomoji_recent", "🐶").apply()
            val root = if (hardware) {
                panel.showHardwareEmoji()
                panel.hardwareBar.findViewWithTag<View>("ime-hardware-emoji")
            } else {
                panel.openEmojiPanel()
                panel.findViewWithTag<View>("ime-kaomoji-panel")
            }
            assertEquals("$hardware/$mode", mode == "normal", description(root, "最近") != null)
            actions.clear()
            checkNotNull(description(root, "删除")).performClick()
            assertEquals(listOf(ImeKeyAction.Backspace), actions)
            checkNotNull(description(root, "输入 😀")).performClick()
            assertEquals(if (mode == "normal") "😀\n🐶" else "🐶", prefs.getString("ime_kaomoji_recent", null))
        }
    }

    @Test fun dictationNeverBackfillsOldSlotsAndOnlyStartsFromTheLiveStandbyPage() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c = owner.get()
            val prefs = c.getSharedPreferences("openless_ime_ui", 0)
            assertEquals(listOf("polish", "translation", "computer", "settings"), ImeToolbarConfig.visible(prefs))
            val old = listOf("modes", "polish")
            prefs.edit().putString("ime_toolbar_order", "voice,modes,polish")
                .putString("ime_toolbar_hidden", (ImeToolbarConfig.labels.keys - old.toSet() - "dictation").joinToString(",")).apply()
            val before = prefs.all.toMap()
            assertEquals(old, ImeToolbarConfig.visible(prefs))
            val palette = ImePalette.resolve(false)
            var starts = 0
            var hides = 0
            val features = mutableListOf<String>()
            val header = ImeKeyboardHeader(c, palette, View(c), null, {}, {}, {}, { hides++ })
            val panel = ImeTypingPanel(c, palette, header, {}, {}, { false }, {},
                onToolbarVoice = { starts++ }, onRequestFeature = { features += it; null })
            c.setContentView(panel)
            panel.renderKeyboard(ImeKeyboardLayer.LETTERS, ImeTypingLanguage.PINYIN, ImeLetterCase.LOWER, "Enter", false)
            val main = shadowOf(Looper.getMainLooper())
            main.idleFor(Duration.ofMillis(100))
            val headerHeight = header.height
            fun click(tag: String) = panel.findViewWithTag<View>(tag).performClick()
            assertNull(header.findViewWithTag<View>("ime-toolbar-dictation"))
            panel.openTool("customize")
            click("ime-toolbar-option-dictation")
            click("ime-toolbar-editor-cancel")
            assertEquals(before, prefs.all)
            panel.openTool("customize")
            click("ime-toolbar-option-dictation")
            click("ime-toolbar-editor-done")
            main.idleFor(Duration.ofMillis(100))
            assertEquals(old + "dictation", ImeToolbarConfig.visible(prefs))
            assertEquals(headerHeight, header.height)
            assertEquals(4, header.findViewWithTag<ViewGroup>("ime-toolbar-fixed-slots").childCount)
            assertTrue(header.findViewWithTag<View>("ime-toolbar-hide").isShown)
            click("ime-toolbar-hide")
            assertEquals(1, hides)
            click("ime-toolbar-dictation")
            val stale = panel.findViewWithTag<View>("ime-dictation-start")
            click("ime-dictation-back")
            stale.performClick()
            assertEquals(0, starts)
            click("ime-toolbar-dictation")
            panel.submitCandidates(listOf(ImeTypingPanel.Candidate("你", {})), "ni", displayFrame = true)
            assertNull(panel.findViewWithTag<View>("ime-dictation-start"))
            assertTrue(!header.findViewWithTag<View>("ime-toolbar-dictation").isShown)
            panel.openTool("dictation")
            assertNull(panel.findViewWithTag<View>("ime-dictation-standby"))
            panel.submitCandidates(emptyList(), null, displayFrame = true)
            click("ime-toolbar-dictation")
            assertEquals(0, starts)
            assertTrue(features.isEmpty())
            val start = panel.findViewWithTag<View>("ime-dictation-start")
            start.performClick(); start.performClick()
            assertEquals(1, starts)
            assertNull(panel.findViewWithTag<View>("ime-dictation-standby"))
            click("ime-toolbar-modes")
            assertTrue(features.isEmpty())
            panel.restoreHardwareTyping()
            click("ime-toolbar-polish")
            assertEquals(listOf("polish"), features)
            assertEquals(1, starts)
        }
    }

    @Test fun opaqueTextSurfaceDoesNotCoverNativeFunctionKeys() {
        val service = Robolectric.buildService(OpenLessImeService::class.java).get()
        service.getSharedPreferences("openless_ime_ui", 0).edit().putBoolean("ime_number_row", true).apply()
        val previous = ImeSurfaceHost.candidate
        try {
            // Like Compose KeyFaces, cover the entire grid, not just the text rectangles.
            ImeSurfaceHost.candidate = ImeControlFactory { context, _ ->
                object : ImeControlSlot(context) {
                    override fun render(content: ImeControlContent) {
                        if (content is ImeControlContent.Keys) setBackgroundColor(Color.MAGENTA)
                    }
                    override fun cancelInteractions() = Unit
                }
            }
            val panel = ImeTypingPanel(service, ImePalette.resolve(false), View(service), {}, {}, { false }, {})
            fun render(layer: ImeKeyboardLayer): ViewGroup {
                panel.renderKeyboard(layer, ImeTypingLanguage.PINYIN, ImeLetterCase.LOWER, "Enter", false)
                val grid = panel.findViewWithTag<View>("ime-key-backspace").parent as ViewGroup
                grid.measure(View.MeasureSpec.makeMeasureSpec(1080, View.MeasureSpec.EXACTLY),
                    View.MeasureSpec.makeMeasureSpec(738, View.MeasureSpec.EXACTLY))
                grid.layout(0, 0, 1080, 738)
                return grid
            }
            val grid = render(ImeKeyboardLayer.LETTERS)
            val rows = listOf("top_number_0", "letters_r1_c1", "letters_r2_c1", "backspace", "space")
                .map { grid.findViewWithTag<View>("ime-key-$it") }
            assertEquals(rows[1].height, rows[0].height)
            val toolbar = (54 * service.resources.displayMetrics.density).toInt()
            assertEquals(66, panel.numberRowExtraPx(toolbar + 718))
            assertTrue(rows.first().height > 0 && rows.last().bottom <= grid.height)
            assertTrue(rows.zipWithNext().all { (a, b) -> a.bottom <= b.top })
            val bitmap = Bitmap.createBitmap(grid.width, grid.height, Bitmap.Config.ARGB_8888)
            grid.draw(Canvas(bitmap))
            fun center(id: String): Int {
                val key = grid.findViewWithTag<View>("ime-key-$id")
                return bitmap.getPixel((key.left + key.right) / 2, (key.top + key.bottom) / 2)
            }
            assertEquals("text surface must be present", Color.MAGENTA, center("top_number_0"))
            for (id in listOf("shift", "backspace", "mode_symbols", "language", "space", "mode_numbers", "enter")) {
                assertNotEquals(id, Color.MAGENTA, center(id))
            }
            val numeric = render(ImeKeyboardLayer.NUMBERS)
            assertEquals(66, panel.numberRowExtraPx(toolbar + 718))
            render(ImeKeyboardLayer.SYMBOLS)
            assertEquals(66, panel.numberRowExtraPx(toolbar + 718))
            assertEquals(View.INVISIBLE, numeric.getChildAt(numeric.childCount - 1).visibility)
        } finally {
            ImeSurfaceHost.candidate = previous
        }
    }

    @Test fun numberRowAddsOnlyItsGrowthAndHonorsSmallWindowBounds() {
        val service = Robolectric.buildService(OpenLessImeService::class.java).get()
        val prefs = service.getSharedPreferences("openless_ime_ui", 0)
        val panel = ImeTypingPanel(service, ImePalette.resolve(false), View(service), {}, {}, { false }, {})
        OpenLessImeService::class.java.getDeclaredField("typingPanel").apply { isAccessible = true }.set(service, panel)
        val shell = OpenLessImeService::class.java.getDeclaredMethod("applyKeyboardRaise", View::class.java)
            .apply { isAccessible = true }.invoke(service, panel) as ViewGroup
        val host = shell.getChildAt(0)
        fun measure(enabled: Boolean, limit: Int = 0): Int {
            prefs.edit().putBoolean("ime_number_row", enabled).commit()
            panel.renderKeyboard(ImeKeyboardLayer.LETTERS, ImeTypingLanguage.PINYIN, ImeLetterCase.LOWER, "Enter", false)
            // The shell samples the row preference before its raised host sizes the keys.
            shell.measure(View.MeasureSpec.makeMeasureSpec(480, View.MeasureSpec.EXACTLY),
                View.MeasureSpec.makeMeasureSpec(0, View.MeasureSpec.UNSPECIFIED))
            host.measure(View.MeasureSpec.makeMeasureSpec(480, View.MeasureSpec.EXACTLY),
                View.MeasureSpec.makeMeasureSpec(limit, if (limit == 0) View.MeasureSpec.UNSPECIFIED else View.MeasureSpec.AT_MOST))
            host.layout(0, 0, host.measuredWidth, host.measuredHeight)
            val space = panel.findViewWithTag<View>("ime-key-space")
            val bounds = Rect(0, 0, space.width, space.height)
            panel.offsetDescendantRectToMyCoords(space, bounds)
            assertTrue(space.height > 0 && bounds.bottom <= panel.height)
            assertEquals(enabled, panel.findViewWithTag<View>("ime-key-top_number_0") != null)
            return host.height
        }
        val normal = measure(false)
        val taller = measure(true)
        assertTrue(taller > normal)
        assertEquals(normal + panel.numberRowExtraPx(service.keyboardPanelHeightPx()), taller)
        assertTrue(measure(true, normal - 20) <= normal - 20)
        assertEquals(normal, measure(false))
    }

    @Test fun heldDeleteClearsOnlyOnReleaseInsideTheActualVisibleHint() = verifyDelete(false)
    @Test fun t9HeldDeleteUsesTheSameVisibleTarget() = verifyDelete(true)

    private fun verifyDelete(t9: Boolean) {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c = owner.get()
            var clears = 0
            var preeditClears = 0
            var deletes = 0
            val panel = ImeTypingPanel(c, ImePalette.resolve(false), View(c), { if (it == ImeKeyAction.Backspace) deletes++ }, {}, { false }, {},
                onClearPreedit = { preeditClears++ },
                acquireClearField = { { clears++; Unit } })
            c.setContentView(panel)
            panel.renderKeyboard(ImeKeyboardLayer.LETTERS, ImeTypingLanguage.PINYIN, ImeLetterCase.LOWER, "Enter", false)
            if (t9) panel.setExperimentalT9(true, emptyList())
            val main = shadowOf(Looper.getMainLooper())
            main.idleFor(Duration.ofMillis(100))
            var useT9 = t9
            fun key() = panel.findViewWithTag<View>(if (useT9) "ime-t9-delete" else "ime-key-backspace")
            val hint = panel.findViewWithTag<View>("ime-clear-hint-bar")
            fun bounds(v: View) = Rect(0, 0, v.width, v.height).also { panel.offsetDescendantRectToMyCoords(v, it) }
            var down = 0L
            fun touch(action: Int, x: Float, y: Float) {
                val now = SystemClock.uptimeMillis()
                if (action == MotionEvent.ACTION_DOWN) down = now
                val event = MotionEvent.obtain(down, now, action, x, y, 0)
                try { panel.dispatchTouchEvent(event) } finally { event.recycle() }
            }
            fun hold(): Rect {
                val k = bounds(key())
                touch(MotionEvent.ACTION_DOWN, k.exactCenterX(), k.exactCenterY())
                assertEquals(View.GONE, hint.visibility)
                main.idleFor(Duration.ofMillis(560))
                assertTrue(hint.isShown)
                assertTrue("hint must be above the pressed delete key", bounds(hint).bottom <= k.top)
                return bounds(hint)
            }
            for (scenario in listOf("side", "above", "exit", "cancel", "inside")) {
                val rect = hold()
                val visible = Rect()
                assertTrue("hint=$rect key=${bounds(key())} panel=${panel.width}x${panel.height}", hint.getLocalVisibleRect(visible))
                val x = rect.exactCenterX(); val y = rect.exactCenterY()
                touch(MotionEvent.ACTION_MOVE, x, y)
                assertTrue("move=$rect key=${bounds(key())} visible=$visible", hint.isShown)
                assertEquals(0, clears)
                when (scenario) {
                    "side" -> touch(MotionEvent.ACTION_UP, rect.left - 1f, y)
                    "above" -> touch(MotionEvent.ACTION_UP, x, rect.top - 1f)
                    "exit" -> {
                        touch(MotionEvent.ACTION_MOVE, x, rect.bottom.toFloat())
                        touch(MotionEvent.ACTION_UP, x, y)
                    }
                    "cancel" -> touch(MotionEvent.ACTION_CANCEL, x, y)
                    else -> touch(MotionEvent.ACTION_UP, x, y)
                }
                assertEquals(scenario, if (scenario == "inside") 1 else 0, clears)
                assertEquals(View.GONE, hint.visibility)
            }
            if (t9) for (next in listOf(false, true)) {
                useT9 = next
                panel.setExperimentalT9(next, emptyList())
                main.idleFor(Duration.ofMillis(100))
                val baseline = clears
                val outside = hold()
                touch(MotionEvent.ACTION_UP, outside.left - 1f, outside.exactCenterY())
                assertEquals(baseline, clears)
                val target = hold()
                touch(MotionEvent.ACTION_UP, target.exactCenterX(), target.exactCenterY())
                assertEquals(baseline + 1, clears)
            }
            val committedClears = clears
            panel.submitCandidates(emptyList(), "ni")
            main.idleFor(Duration.ofMillis(100))
            val before = deletes
            val k = bounds(key())
            touch(MotionEvent.ACTION_DOWN, k.exactCenterX(), k.exactCenterY())
            main.idleFor(Duration.ofMillis(800))
            touch(MotionEvent.ACTION_UP, k.exactCenterX(), k.exactCenterY())
            assertEquals(1, preeditClears)
            assertEquals(before, deletes)
            assertEquals(committedClears, clears)
            assertEquals(View.GONE, hint.visibility)
        }
    }
}
