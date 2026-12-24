package com.openless.app

import android.app.Activity
import android.app.Application
import android.os.Looper
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import android.widget.FrameLayout
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import java.time.Duration

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], application = Application::class, manifest = Config.NONE)
class ImeKeyboardSwipePickerTest {
    private class Fixture(val activity: Activity, t9: Boolean = false) {
        val choices = mutableListOf<String>()
        val actions = mutableListOf<ImeKeyAction>()
        val panel = ImeTypingPanel(activity, ImePalette.resolve(false), View(activity), { actions += it }, {}, { false }, {}, onKeyboardChoice = { choices += it })
        val key: View
        var time = 10L
        init {
            activity.getSharedPreferences("openless_ime_ui", 0).edit().clear().commit()
            activity.setContentView(panel)
            panel.renderKeyboard(ImeKeyboardLayer.LETTERS, ImeTypingLanguage.PINYIN, ImeLetterCase.LOWER, "Enter", false)
            if (t9) panel.setExperimentalT9(true, emptyList())
            layout()
            shadowOf(Looper.getMainLooper()).idle()
            key = if (t9) panel.findViewWithTag("ime-t9-language") else findLanguage(panel)!!
        }
        private fun findLanguage(root: View): View? {
            if (root.tag == "ime-key-language") return root
            if (root is ViewGroup) for (i in 0 until root.childCount) findLanguage(root.getChildAt(i))?.let { return it }
            return null
        }
        fun layout() {
            panel.measure(View.MeasureSpec.makeMeasureSpec(1080, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(900, View.MeasureSpec.EXACTLY))
            panel.layout(0, 0, 1080, 900)
        }
        fun center(view: View): Pair<Float, Float> {
            val at = IntArray(2); val root = IntArray(2)
            view.getLocationOnScreen(at); panel.getLocationOnScreen(root)
            return (at[0] - root[0] + view.width / 2f) to (at[1] - root[1] + view.height / 2f)
        }
        fun event(action: Int, point: Pair<Float, Float> = center(key)) {
            time += 20
            val at = IntArray(2); panel.getLocationOnScreen(at)
            val e = MotionEvent.obtain(10, time, action, point.first + at[0], point.second + at[1], 0)
            e.offsetLocation(-at[0].toFloat(), -at[1].toFloat())
            panel.dispatchTouchEvent(e); e.recycle()
        }
        fun hold() {
            // Every surface (26-key, T9, handwriting, stroke) opens the compact
            // keyboard-mode/form popup on long press; the old slide picker is retired.
            event(MotionEvent.ACTION_DOWN)
            shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(1100))
            assertNotNull("key=${key.tag} shown=${key.isShown} panel=${panel.width}x${panel.height}",
                panel.findViewWithTag<View>("ime-keyboard-mode-popup"))
            event(MotionEvent.ACTION_UP)
        }
        fun select(id: String) {
            assertTrue(actions.isEmpty()); assertTrue(choices.isEmpty())
            val target = panel.findViewWithTag<View>("ime-keyboard-mode-$id")
            assertNotNull("mode $id must be listed in the popup", target)
            target!!.performClick()
            assertEquals(listOf(id), choices)
            assertNull(panel.findViewWithTag<View>("ime-keyboard-mode-popup"))
        }
    }
    @Test fun earlyUpwardDriftDoesNotLoseTheHeldPointer() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            for (t9 in listOf(false, true)) {
                val f = Fixture(owner.get(), t9)
                val (x, y) = f.center(f.key)
                f.event(MotionEvent.ACTION_DOWN)
                f.event(MotionEvent.ACTION_MOVE, x to y - 24 * f.panel.resources.displayMetrics.density)
                if (t9) {
                    // T9/handwriting swipe-up opens the popup as soon as the swipe qualifies.
                    assertNotNull(f.panel.findViewWithTag<View>("ime-keyboard-mode-popup"))
                } else {
                    // Full keyboard: upward drift is inert; the long-press timer opens the popup.
                    assertNull(f.panel.findViewWithTag<View>("ime-keyboard-mode-popup"))
                }
                shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(1100))
                assertNotNull(f.panel.findViewWithTag<View>("ime-keyboard-mode-popup"))
                f.event(MotionEvent.ACTION_UP)
                f.select("double")
            }
        }
    }
    @Test fun shortLanguageTapStillTogglesWithoutPicker() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            for (t9 in listOf(false, true)) {
                val f = Fixture(owner.get(), t9)
                f.event(MotionEvent.ACTION_DOWN); f.event(MotionEvent.ACTION_UP)
                assertEquals(listOf(ImeKeyAction.Language), f.actions); assertTrue(f.choices.isEmpty())
                assertNull(f.panel.findViewWithTag<View>("ime-keyboard-mode-popup"))
            }
        }
    }
    @Test fun holdOpensModePopupAndRoutesEveryRealKeyboardFromBothFullAndNineKey() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            for (t9 in listOf(false, true)) for (id in listOf("pinyin26", "pinyin9", "handwriting", "wubi", "double", "stroke")) {
                val f = Fixture(owner.get(), t9); f.hold()
                assertNull(f.panel.findViewWithTag<View>("ime-keyboard-swipe-picker"))
                val modeList = f.panel.findViewWithTag<ViewGroup>("ime-keyboard-mode-list")
                // Six real keyboard modes plus the seventh system-selector row,
                // which is not an ordinary mode (see ImeBottomRowAcceptanceTest).
                assertEquals("six real modes + seventh system-selector row", ImeKeyboardChoices.all.size + 1, modeList.childCount)
                val systemRow = modeList.getChildAt(ImeKeyboardChoices.all.size)
                assertEquals("ime-system-input-method", systemRow.tag.toString())
                assertTrue(systemRow.isClickable)
                assertTrue(systemRow.contentDescription?.toString()?.contains("系统选择器") == true)
                assertNull("seventh row must not be an ordinary keyboard mode", f.panel.findViewWithTag<View>("ime-keyboard-mode-system"))
                assertTrue(ImeKeyboardChoices.all.none { it.id == "system" })
                f.select(id)
            }
        }
    }
    @Test fun releaseWithoutSlidingOrOutsideHotRegionNeverSwitchesOrToggles() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            for (t9 in listOf(false, true)) for (outside in listOf(false, true)) {
                val f = Fixture(owner.get(), t9); f.hold()
                if (outside) {
                    f.event(MotionEvent.ACTION_MOVE, -30f to -30f)
                    f.event(MotionEvent.ACTION_UP, -30f to -30f)
                }
                assertTrue(f.choices.isEmpty()); assertTrue(f.actions.isEmpty())
                assertNull(f.panel.findViewWithTag<View>("ime-keyboard-swipe-picker"))
                f.panel.dismissKeyboardModePopup()
                assertNull(f.panel.findViewWithTag<View>("ime-keyboard-mode-popup"))
            }
        }
    }
    @Test fun cancelMultitouchLifecycleAndModeChangeRevokePendingAndOpenPicker() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            for (t9 in listOf(false, true)) for (open in listOf(false, true)) for (kind in listOf("cancel", "multitouch", "hidden", "detach", "mode")) {
                val f = Fixture(owner.get(), t9)
                if (open) f.hold() else f.event(MotionEvent.ACTION_DOWN)
                when (kind) {
                    "cancel" -> f.event(MotionEvent.ACTION_CANCEL)
                    "multitouch" -> f.event(MotionEvent.ACTION_POINTER_DOWN)
                    "hidden" -> f.panel.visibility = View.GONE
                    "detach" -> owner.get().setContentView(View(owner.get()))
                    "mode" -> f.panel.cancelInteractions()
                }
                shadowOf(Looper.getMainLooper()).idleFor(Duration.ofSeconds(2))
                f.event(MotionEvent.ACTION_UP)
                assertTrue("$t9/$open/$kind", f.choices.isEmpty()); assertTrue(f.actions.isEmpty())
                assertNull(f.panel.findViewWithTag<View>("ime-keyboard-swipe-picker"))
                if (!open || kind in listOf("hidden", "detach", "mode")) {
                    assertNull("$t9/$open/$kind", f.panel.findViewWithTag<View>("ime-keyboard-mode-popup"))
                }
                f.panel.dismissKeyboardModePopup()
                assertNull(f.panel.findViewWithTag<View>("ime-keyboard-mode-popup"))
            }
        }
    }
    @Test fun strokeLanguageUsesSameHoldSelectorAndShortTapRoutesEnglish() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val activity = owner.get(); val choices = mutableListOf<String>()
            val panel = ImeStrokePanel(activity, ImePalette.resolve(false), View(activity), false, {}, {}, {}, onKeyboardChoice = { choices += it })
            activity.setContentView(panel)
            panel.measure(View.MeasureSpec.makeMeasureSpec(1080, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(900, View.MeasureSpec.EXACTLY)); panel.layout(0, 0, 1080, 900)
            shadowOf(Looper.getMainLooper()).idle()
            val key = panel.findViewWithTag<View>("ime-stroke-language")
            fun touch(action: Int) { val e = MotionEvent.obtain(10, 20, action, 5f, 5f, 0); key.dispatchTouchEvent(e); e.recycle() }
            touch(MotionEvent.ACTION_DOWN); touch(MotionEvent.ACTION_UP); assertEquals(listOf("english"), choices)
            touch(MotionEvent.ACTION_DOWN); shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(1100))
            assertNotNull(panel.findViewWithTag<View>("ime-keyboard-mode-popup"))
            panel.setBlocked(true); touch(MotionEvent.ACTION_UP)
            assertNull(panel.findViewWithTag<View>("ime-keyboard-mode-popup")); assertEquals(1, choices.size)
        }
    }
    @Test fun handwritingLanguageHoldOpensModePopupAndShortTapToggles() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c = owner.get()
            c.getSharedPreferences("openless_ime_ui", 0).edit().clear().commit()
            val actions = mutableListOf<ImeKeyAction>(); val choices = mutableListOf<String>()
            val panel = ImeTypingPanel(c, ImePalette.resolve(false), View(c), { actions += it }, {}, { false }, {}, onKeyboardChoice = { choices += it })
            panel.showLocalChinese("handwriting", emptyList()) {}
            c.setContentView(FrameLayout(c).apply { addView(panel, FrameLayout.LayoutParams(1080, 900)) })
            shadowOf(Looper.getMainLooper()).idle()
            panel.measure(View.MeasureSpec.makeMeasureSpec(1080, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(900, View.MeasureSpec.EXACTLY))
            panel.layout(0, 0, 1080, 900)
            val key = requireNotNull(panel.findViewWithTag<View>("ime-handwriting-language"))
            fun touch(action: Int) { val e = MotionEvent.obtain(10, 20, action, 5f, 5f, 0); key.dispatchTouchEvent(e); e.recycle() }
            touch(MotionEvent.ACTION_DOWN); touch(MotionEvent.ACTION_UP)
            assertEquals(listOf(ImeKeyAction.Language), actions)
            touch(MotionEvent.ACTION_DOWN); shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(1100))
            assertNotNull(panel.findViewWithTag<View>("ime-keyboard-mode-popup"))
            val wubi = requireNotNull(panel.findViewWithTag<View>("ime-keyboard-mode-wubi"))
            wubi.performClick()
            assertEquals(listOf("wubi"), choices)
            assertNull(panel.findViewWithTag<View>("ime-keyboard-mode-popup"))
        }
    }
}
