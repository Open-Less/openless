package com.openless.app

import android.app.Activity
import android.app.Application
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Rect
import android.os.Looper
import android.os.SystemClock
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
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
            assertEquals(0, panel.numberRowExtraPx(toolbar + 718))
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
