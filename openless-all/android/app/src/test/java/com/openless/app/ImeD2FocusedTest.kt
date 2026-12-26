package com.openless.app

import android.app.Activity
import android.app.Application
import android.graphics.Rect
import android.inputmethodservice.InputMethodService
import android.os.Looper
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import android.widget.FrameLayout
import android.widget.TextView
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.time.Duration

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], application = Application::class, manifest = Config.NONE, qualifiers = "w1080dp-h1920dp")
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class ImeD2FocusedTest {
    private val palette = ImePalette.resolve(false)
    private fun layout(v: View) {
        v.measure(View.MeasureSpec.makeMeasureSpec(1080, View.MeasureSpec.EXACTLY),
            View.MeasureSpec.makeMeasureSpec(900, if (v is ImeSurfaceHost) View.MeasureSpec.AT_MOST else View.MeasureSpec.EXACTLY))
        v.layout(0, 0, v.measuredWidth, v.measuredHeight)
    }
    private fun send(root: ViewGroup, key: View, action: Int) {
        val rect = Rect(0, 0, key.width, key.height)
        root.offsetDescendantRectToMyCoords(key, rect)
        val event = MotionEvent.obtain(0, android.os.SystemClock.uptimeMillis(), action, rect.exactCenterX(), rect.exactCenterY(), 0)
        try { root.dispatchTouchEvent(event) } finally { event.recycle() }
    }

    @Test fun digitsAndAllThreePopupChoicesBypassBothLetterAndCompositionRoutes() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c = owner.get()
            c.getSharedPreferences("openless_ime_ui", 0).edit().putBoolean("ime_number_row", true).commit()
            val writes = mutableListOf<String>()
            val panel = ImeTypingPanel(c, palette, View(c), { fail("composing action $it") }, {}, {false}, {},
                onLetterTouch = { _, _, _, _ -> error("not a letter tap") }, onDirectKey = { writes.add(it) })
            c.setContentView(panel)
            for (language in ImeTypingLanguage.entries) {
                panel.renderKeyboard(ImeKeyboardLayer.LETTERS, language, ImeLetterCase.LOWER, "Enter", false)
                layout(panel); writes.clear()
                for (i in 0..9) {
                    val digit = panel.findViewWithTag<View>("ime-key-top_number_$i")
                    send(panel, digit, MotionEvent.ACTION_DOWN); send(panel, digit, MotionEvent.ACTION_UP)
                }
                assertEquals("1234567890", writes.joinToString(""))
                val q = panel.findViewWithTag<View>("ime-key-letters_r1_c1")
                for (i in 0..2) {
                    assertTrue(q.performLongClick()); layout(panel)
                    val bubble = panel.findViewWithTag<ViewGroup>("ime-long-press-choices")
                    assertEquals(3, bubble.childCount)
                    assertEquals(listOf("Q", "1", "q"), (0..2).map { (bubble.getChildAt(it) as TextView).text.toString() })
                    assertTrue(bubble.getChildAt(i).performClick())
                }
                assertEquals("1234567890Q1q", writes.joinToString(""))
            }
        }
    }

    @Test fun idleEditorReceivesExactTextWithoutStartingRimeInEitherLanguage() {
        val service = Robolectric.buildService(OpenLessImeService::class.java).get()
        val connection = android.view.inputmethod.BaseInputConnection(View(service), true)
        InputMethodService::class.java.getDeclaredField("mStartedInputConnection").apply { isAccessible = true }.set(service, connection)
        val commit = service.javaClass.getDeclaredMethod("commitDirectKey", String::class.java).apply { isAccessible = true }
        val language = service.javaClass.getDeclaredField("latinInputMode").apply { isAccessible = true }
        for (mode in listOf(OpenLessImeService.LatinInputMode.ENGLISH, OpenLessImeService.LatinInputMode.PINYIN)) {
            language.set(service, mode)
            requireNotNull(connection.editable).clear()
            val expected = "1234567890Qq'~"
            expected.forEach { commit.invoke(service, it.toString()) }
            assertEquals(expected, connection.editable.toString())
        }
    }

    @Test fun serviceKeepsMeasuredShellAndInsetsDuringRepeatedGridStrokeSwaps() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val service = Robolectric.buildService(OpenLessImeService::class.java).get()
            for (name in listOf("mInputFrame", "mCandidatesFrame")) InputMethodService::class.java.getDeclaredField(name)
                .apply { isAccessible = true }.set(service, FrameLayout(service))
            val host = ImeSurfaceHost(service)
            fun set(name: String, value: Any?) = service.javaClass.getDeclaredField(name).apply { isAccessible = true }.set(service, value)
            set("surfaceHost", host); owner.get().setContentView(host)
            val mount = service.javaClass.getDeclaredMethod("applyKeyboardRaise", View::class.java).apply { isAccessible = true }
            var shell: ImeFlexShell? = null
            var expected: List<Int>? = null
            fun geometry(): List<Int> {
                val insets = InputMethodService.Insets(); service.onComputeInsets(insets)
                return listOf(host.height, shell!!.height, insets.contentTopInsets, insets.visibleTopInsets, shell!!.touchBounds().height())
            }
            repeat(8) { index ->
                val typing = if (index % 2 == 0) ImeTypingPanel(service, palette, View(service), {}, {}, {false}, {}) else null
                val panel = typing ?: ImeStrokePanel(service, palette, View(service), false, {}, {}, {})
                set("typingPanel", typing)
                val next = mount.invoke(service, panel) as ImeFlexShell
                if (shell != null) { assertSame(shell, next); assertEquals(expected, geometry()) }
                shell = next; host.render(next, null); layout(host)
                if (expected == null) expected = geometry()
                assertEquals(expected, geometry()); assertTrue(next.height > 0)
            }
        }
    }

    @Test fun strokeHoldKeepsOriginalPanelAndReleasesAgainstVisibleTargets() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c = owner.get()
            val releases = mutableListOf<ImeVoiceSlide.Target>()
            lateinit var host: ImePanelVoiceHost
            val panel = ImeStrokePanel(c, palette, View(c), false, { command ->
                assertEquals("voice_hold", command); host.beginHold()
            }, {}, {})
            panel.render("", false, false, false, 0, 1, emptyList(), listOf("，", "。"))
            host = ImePanelVoiceHost(panel, palette, false) { releases.add(it) }
            c.setContentView(FrameLayout(c).apply { addView(host, FrameLayout.LayoutParams(1080, 900)) })
            shadowOf(Looper.getMainLooper()).idle(); layout(host)
            fun spaceKey(v: View): View? {
                if (v.contentDescription == "空格，上滑输入0，长按说话") return v
                if (v is ViewGroup) for (i in 0 until v.childCount) spaceKey(v.getChildAt(i))?.let { return it }
                return null
            }
            val space = requireNotNull(spaceKey(panel))
            send(host, space, MotionEvent.ACTION_DOWN)
            assertTrue(space.isPressed)
            shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(1000)); layout(host)
            val row = host.findViewWithTag<ViewGroup>("ime-voice-slide-targets")
            assertSame(panel, host.getChildAt(0)); assertTrue(host.findViewWithTag<View>("ime-voice-sheet") is ImeVoiceOverlay)
            send(host, row.getChildAt(0), MotionEvent.ACTION_UP)
            assertEquals(listOf(ImeVoiceSlide.Target.POLISH), releases)
            assertNull(host.findViewWithTag<View>("ime-voice-slide-targets"))
        }
    }
}
