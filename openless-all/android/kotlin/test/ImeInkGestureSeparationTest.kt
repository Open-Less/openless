package com.openless.app

import android.app.Activity
import android.view.View
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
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
 * Overlay handwriting must coexist with the ordinary letter-key long press and
 * with the space row's cursor drag: each stream owns exactly one consumer.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29])
@LooperMode(LooperMode.Mode.PAUSED)
class ImeInkGestureSeparationTest {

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
        val decoder = object : ImeLiveDecoder {
            override fun decode(raw: String) = CompletableFuture.completedFuture(emptyList<String>())
        }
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
        val metrics = panel.resources.displayMetrics
        panel.measure(View.MeasureSpec.makeMeasureSpec(metrics.widthPixels, View.MeasureSpec.EXACTLY),
            View.MeasureSpec.makeMeasureSpec(metrics.heightPixels, View.MeasureSpec.EXACTLY))
        panel.layout(0, 0, metrics.widthPixels, metrics.heightPixels)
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
        panel.dispatchTouchEvent(event)
        event.recycle()
    }

    private fun idle(panel: View, ms: Long) {
        shadowOf(android.os.Looper.getMainLooper()).idleFor(Duration.ofMillis(ms))
    }

    @Test fun heldLetterOpensItsPopupInsteadOfStartingAStroke() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val actions = mutableListOf<ImeKeyAction>()
            val moves = mutableListOf<Int>()
            val panel = overlayPanel(owner.get(), actions, moves)
            val (x, y) = center(panel, "ime-key-letters_r1_c1")
            touch(panel, android.view.MotionEvent.ACTION_DOWN, x, y, 120)
            idle(panel, 320)
            assertEquals(View.VISIBLE, panel.findViewWithTag<View>("ime-long-press-choices").visibility)
            assertNull(getField<ImeLazyInkOverlay>(panel, "letterInk").content)
            touch(panel, android.view.MotionEvent.ACTION_UP, x, y, 440)
            shadowOf(android.os.Looper.getMainLooper()).idle()
        }
    }

    @Test fun dragOnALetterBecomesAStrokeAndNeverTapsTheKey() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val actions = mutableListOf<ImeKeyAction>()
            val moves = mutableListOf<Int>()
            val panel = overlayPanel(owner.get(), actions, moves)
            val (x, y) = center(panel, "ime-key-letters_r1_c1")
            touch(panel, android.view.MotionEvent.ACTION_DOWN, x, y, 120)
            touch(panel, android.view.MotionEvent.ACTION_MOVE, x + 60f, y + 10f, 140)
            assertTrue(getField<Boolean>(panel, "inkPointer"))
            touch(panel, android.view.MotionEvent.ACTION_MOVE, x + 90f, y + 30f, 160)
            touch(panel, android.view.MotionEvent.ACTION_UP, x + 90f, y + 30f, 180)
            shadowOf(android.os.Looper.getMainLooper()).idle()
            assertTrue(actions.isEmpty())
            assertTrue(moves.isEmpty())
        }
    }

    @Test fun spaceRowStillMovesTheCursorAndNeverBecomesInk() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val actions = mutableListOf<ImeKeyAction>()
            val moves = mutableListOf<Int>()
            val panel = overlayPanel(owner.get(), actions, moves)
            val (x, y) = center(panel, "ime-key-space")
            touch(panel, android.view.MotionEvent.ACTION_DOWN, x, y, 120)
            touch(panel, android.view.MotionEvent.ACTION_MOVE, x + 80f, y, 140)
            touch(panel, android.view.MotionEvent.ACTION_MOVE, x + 160f, y, 160)
            touch(panel, android.view.MotionEvent.ACTION_UP, x + 160f, y, 180)
            shadowOf(android.os.Looper.getMainLooper()).idle()
            assertTrue(moves.isNotEmpty())
            assertTrue(getField<Boolean>(panel, "inkPointer").not())
            assertNull(getField<ImeLazyInkOverlay>(panel, "letterInk").content)
        }
    }

    // Task gest: with Glide selected every letter capture owns a glide buffer,
    // so the old `normal = path == null` gate silently disabled the key's own
    // up-swipe and long press. An up-swipe must still commit the secondary.
    @Test fun upSwipeOnALetterStillCommitsItsSecondaryWhileGlideOwnsThePath() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val actions = mutableListOf<ImeKeyAction>()
            val prefs = owner.get().getSharedPreferences("openless_ime_ui", 0)
            prefs.edit().clear()
                .putString("ime_letter_gesture_mode", ImeLetterGestureMode.Glide.name)
                .putInt("ime_hold_delay", 250)
                .putBoolean("ime_swipe_symbols", true)
                .putBoolean("ime_long_press_symbols", true)
                .putBoolean("ime_letter_cursor", true)
                .putBoolean("ime_number_row", false)
                .commit()
            val panel = ImeTypingPanel(owner.get(), ImePalette.resolve(false), View(owner.get()),
                { actions.add(it) }, {}, { false }, {},
                collectLetterTrace = { true }, preferGlide = { true })
            owner.get().setContentView(panel)
            panel.renderKeyboard(ImeKeyboardLayer.LETTERS, ImeTypingLanguage.ENGLISH, ImeLetterCase.LOWER, "Enter", false)
            layout(panel)
            val (x, y) = center(panel, "ime-key-letters_r1_c1")
            touch(panel, android.view.MotionEvent.ACTION_DOWN, x, y, 120)
            touch(panel, android.view.MotionEvent.ACTION_MOVE, x + 4f, y - 70f, 160)
            touch(panel, android.view.MotionEvent.ACTION_UP, x + 4f, y - 70f, 200)
            shadowOf(android.os.Looper.getMainLooper()).idle()
            assertTrue("an up-swipe must commit the key's secondary character",
                actions.contains(ImeKeyAction.Text("1")))
        }
    }
}
