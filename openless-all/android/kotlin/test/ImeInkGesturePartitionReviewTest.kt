package com.openless.app

import android.app.Activity
import android.view.MotionEvent
import android.view.View
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.LooperMode
import org.robolectric.util.ReflectionHelpers.getField
import java.time.Duration
import java.util.concurrent.CompletableFuture

/**
 * Overlay handwriting never steals a gesture that already belongs to the keyboard:
 * a letter's up-swipe, its long-press choices, and the space row's cursor drag.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29])
@LooperMode(LooperMode.Mode.PAUSED)
class ImeInkGesturePartitionReviewTest {

    private val snapshot = ImeLiveSnapshot(JSONObject(
        """{"editor":"1","document_revision":"1","selection":{"start":0,"end":0},"field":"normal","verified":true,"composing_region":false,"document":""}"""
    ), "", "")

    private fun session(): ImeLiveSession {
        val port = object : ImeLivePort {
            override fun capture() = CompletableFuture.completedFuture<ImeLiveSnapshot?>(snapshot)
            override fun execute(grant: JSONObject, claim: (ImeLiveSnapshot) -> Boolean) =
                CompletableFuture.completedFuture(ImeLiveReceipt("not_applied", snapshot, ""))
            override fun legacyBackspace() = CompletableFuture.completedFuture(Unit)
        }
        val decoder = object : ImeLiveDecoder { override fun decode(raw: String) = CompletableFuture.completedFuture(emptyList<String>()) }
        return ImeLiveSession({ _, _, _ -> """{"ok":true,"response":"{\"events\":[]}"}""" }, port, decoder,
            { _, _, _ -> }, {}, proConfig = """{"handwriting":true}""")
    }

    private fun overlayPanel(c: Activity, actions: MutableList<ImeKeyAction>, moves: MutableList<Int>): ImeTypingPanel {
        val prefs = c.getSharedPreferences("openless_ime_ui", 0)
        prefs.edit().clear()
            .putString("ime_letter_gesture_mode", ImeLetterGestureMode.OverlayHandwriting.name)
            .putInt("ime_hold_delay", 250)
            .putBoolean("ime_letter_cursor", true)
            .putBoolean("ime_swipe_symbols", true)
            .putBoolean("ime_long_press_symbols", true)
            .commit()
        val panel = ImeTypingPanel(c, ImePalette.resolve(false), View(c), { actions.add(it) }, {}, { false }, {},
            onCursorMove = { moves.add(it) })
        c.setContentView(panel)
        panel.setStudioOwner(session())
        panel.renderKeyboard(ImeKeyboardLayer.LETTERS, ImeTypingLanguage.ENGLISH, ImeLetterCase.LOWER, "Enter", false)
        layout(panel)
        return panel
    }

    private fun layout(panel: View) {
        val m = panel.resources.displayMetrics
        panel.measure(View.MeasureSpec.makeMeasureSpec(m.widthPixels, View.MeasureSpec.EXACTLY),
            View.MeasureSpec.makeMeasureSpec(m.heightPixels, View.MeasureSpec.EXACTLY))
        panel.layout(0, 0, m.widthPixels, m.heightPixels)
        shadowOf(android.os.Looper.getMainLooper()).idle()
    }

    private fun center(panel: android.view.ViewGroup, tag: String): Pair<Float, Float> {
        val key = panel.findViewWithTag<View>(tag)
        val rect = android.graphics.Rect(0, 0, key.width, key.height)
        panel.offsetDescendantRectToMyCoords(key, rect)
        return rect.exactCenterX() to rect.exactCenterY()
    }

    private fun touch(panel: View, action: Int, x: Float, y: Float, time: Long) {
        val event = android.view.MotionEvent.obtain(100, time, action, x, y, 0)
        panel.dispatchTouchEvent(event); event.recycle()
    }

    private fun touchPointers(panel: View, action: Int, index: Int, points: List<Triple<Int, Float, Float>>, time: Long) {
        val props = points.map { MotionEvent.PointerProperties().apply { id = it.first; toolType = MotionEvent.TOOL_TYPE_FINGER } }.toTypedArray()
        val coords = points.map { MotionEvent.PointerCoords().apply { x = it.second; y = it.third; pressure = 1f; size = 1f } }.toTypedArray()
        val masked = action or (index shl MotionEvent.ACTION_POINTER_INDEX_SHIFT)
        val event = MotionEvent.obtain(100, time, masked, points.size, props, coords, 0, 0, 1f, 1f, 0, 0,
            android.view.InputDevice.SOURCE_TOUCHSCREEN, 0)
        panel.dispatchTouchEvent(event); event.recycle()
    }

    private fun idle(ms: Long) = shadowOf(android.os.Looper.getMainLooper()).idleFor(Duration.ofMillis(ms))

    @Test fun upSwipeOnALetterStillEmitsItsSecondaryCharacter() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val actions = mutableListOf<ImeKeyAction>()
            val panel = overlayPanel(owner.get(), actions, mutableListOf())
            val (x, y) = center(panel, "ime-key-letters_r1_c1")
            touch(panel, MotionEvent.ACTION_DOWN, x, y, 120)
            touch(panel, MotionEvent.ACTION_MOVE, x + 1f, y - 18f, 140)
            touch(panel, MotionEvent.ACTION_MOVE, x + 2f, y - 34f, 160)
            touch(panel, MotionEvent.ACTION_MOVE, x + 2f, y - 46f, 180)
            touch(panel, MotionEvent.ACTION_UP, x + 2f, y - 46f, 200)
            shadowOf(android.os.Looper.getMainLooper()).idle()
            assertNull(getField<ImeLazyInkOverlay>(panel, "letterInk").content)
            assertEquals(listOf("1"), actions.filterIsInstance<ImeKeyAction.Text>().map { it.value })
        }
    }

    @Test fun draggingAfterThePopupOpensChoosesInsteadOfInking() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val actions = mutableListOf<ImeKeyAction>()
            val panel = overlayPanel(owner.get(), actions, mutableListOf())
            val (x, y) = center(panel, "ime-key-letters_r1_c1")
            touch(panel, MotionEvent.ACTION_DOWN, x, y, 120)
            idle(320)
            val bubble = panel.findViewWithTag<View>("ime-long-press-choices")
            assertEquals(View.VISIBLE, bubble.visibility)
            touch(panel, MotionEvent.ACTION_MOVE, x + 90f, y, 400)
            assertNull(getField<ImeLazyInkOverlay>(panel, "letterInk").content)
            assertFalse(getField<Boolean>(panel, "inkPointer"))
            touch(panel, MotionEvent.ACTION_UP, x + 90f, y, 420)
            shadowOf(android.os.Looper.getMainLooper()).idle()
            assertNull(getField<ImeLazyInkOverlay>(panel, "letterInk").content)
            assertTrue(actions.isNotEmpty())
        }
    }

    @Test fun aLiveStrokeSuppressesTheSpaceRowCursor() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val actions = mutableListOf<ImeKeyAction>()
            val moves = mutableListOf<Int>()
            val panel = overlayPanel(owner.get(), actions, moves)
            val (lx, ly) = center(panel, "ime-key-letters_r1_c1")
            val (sx, sy) = center(panel, "ime-key-space")
            touch(panel, MotionEvent.ACTION_DOWN, lx, ly, 120)
            touch(panel, MotionEvent.ACTION_MOVE, lx + 70f, ly + 12f, 140)
            assertTrue(getField<Boolean>(panel, "inkPointer"))
            moves.clear()
            // A second finger lands on the space row while the stroke is in flight.
            touchPointers(panel, MotionEvent.ACTION_POINTER_DOWN, 1,
                listOf(Triple(0, lx + 70f, ly + 12f), Triple(1, sx, sy)), 160)
            touchPointers(panel, MotionEvent.ACTION_MOVE, 0,
                listOf(Triple(0, lx + 70f, ly + 12f), Triple(1, sx + 90f, sy)), 180)
            touchPointers(panel, MotionEvent.ACTION_MOVE, 0,
                listOf(Triple(0, lx + 70f, ly + 12f), Triple(1, sx + 160f, sy)), 200)
            touchPointers(panel, MotionEvent.ACTION_POINTER_UP, 1,
                listOf(Triple(0, lx + 70f, ly + 12f), Triple(1, sx + 160f, sy)), 220)
            touchPointers(panel, MotionEvent.ACTION_UP, 0, listOf(Triple(0, lx + 70f, ly + 12f)), 240)
            shadowOf(android.os.Looper.getMainLooper()).idle()
            assertTrue("cursor moved during the stroke: $moves", moves.isEmpty())
        }
    }
}
