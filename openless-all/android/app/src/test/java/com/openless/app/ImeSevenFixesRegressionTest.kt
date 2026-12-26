package com.openless.app

import android.app.Activity
import android.app.Application
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Rect
import android.inputmethodservice.InputMethodService
import android.os.Looper
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import android.widget.HorizontalScrollView
import android.widget.TextView
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import java.time.Duration

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], application = Application::class, manifest = Config.NONE, qualifiers = "w1080dp-h1920dp")
class ImeSevenFixesRegressionTest {
    private val palette = ImePalette.resolve(false)
    private fun layout(view: View, w: Int = 1080, h: Int = 1400) {
        view.measure(View.MeasureSpec.makeMeasureSpec(w, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(h, View.MeasureSpec.EXACTLY))
        view.layout(0, 0, w, h)
    }
    private fun send(view: View, action: Int, x: Float, y: Float) {
        val origin = IntArray(2); view.getLocationOnScreen(origin)
        MotionEvent.obtain(1, 2, action, x + origin[0], y + origin[1], 0).also {
            it.offsetLocation(-origin[0].toFloat(), -origin[1].toFloat())
            view.dispatchTouchEvent(it); it.recycle()
        }
    }
    private fun set(service: OpenLessImeService, field: String, value: Any) {
        OpenLessImeService::class.java.getDeclaredField(field).apply { isAccessible = true }.set(service, value)
    }
    @Test fun firstLetterAndLastBackspaceNeverMoveTheKeyboardOrAdmitTheTransparentSlot() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val activity = owner.get()
            val service = Robolectric.buildService(OpenLessImeService::class.java).get()
            for (field in listOf("mInputFrame", "mCandidatesFrame")) InputMethodService::class.java.getDeclaredField(field).apply { isAccessible = true }.set(service, android.widget.FrameLayout(service))
            for (form in ImeKeyboardForm.entries.map { it.name }) {
                service.getSharedPreferences("openless_ime_ui", 0).edit().clear().putString("ime_keyboard_form", form).putInt("ime_floating_y", 100).apply()
                val panel = ImeTypingPanel(service, palette, View(service), {}, {}, { false }, {})
                panel.renderKeyboard(ImeKeyboardLayer.LETTERS, ImeTypingLanguage.PINYIN, ImeLetterCase.LOWER, "Enter", false)
                set(service, "typingPanel", panel)
                val wrap = OpenLessImeService::class.java.getDeclaredMethod("applyKeyboardRaise", View::class.java).apply { isAccessible = true }
                val shell = wrap.invoke(service, panel) as ImeFlexShell
                val host = ImeSurfaceHost(service).apply { render(shell, null) }
                set(service, "surfaceHost", host)
                // Like the IME window: the input view is WRAP_CONTENT and bottom-aligned.
                val root = android.widget.FrameLayout(activity).apply {
                    addView(host, android.widget.FrameLayout.LayoutParams(-1, -2, android.view.Gravity.BOTTOM))
                }
                activity.setContentView(root)
                shadowOf(Looper.getMainLooper()).idle()
                val head = panel.preeditHeadroom
                val pill = head.findViewWithTag<View>("ime-preedit-pill")
                var baseline: List<Int>? = null
                for ((state, spelling) in listOf(null, "n", null).withIndex()) {
                    panel.submitCandidates(if (spelling == null) emptyList() else listOf(ImeTypingPanel.Candidate("你", {})), spelling, displayFrame = true)
                    layout(root, h = 1900)
                    val insets = InputMethodService.Insets().also(service::onComputeInsets)
                    val origin = IntArray(2).also(shell::getLocationInWindow)
                    val body = shell.touchBounds().apply { offset(origin[0], origin[1]) }
                    val slot = requireNotNull(ImeVisibleGeometry.inWindow(head))
                    assertFalse("fixed nonempty slot $form/$state", slot.isEmpty)
                    val rail = ImeVisibleGeometry.inWindow(shell.controls.rail)
                    assertEquals(shell.floating && spelling == null, rail != null)
                    assertEquals("slot ends at first control $form/$state", rail?.top ?: body.top, slot.bottom)
                    if (rail != null) assertEquals(body.top, rail.bottom)
                    assertEquals(if (shell.floating) origin[1] + shell.height else body.top, insets.contentTopInsets)
                    assertEquals(insets.contentTopInsets, insets.visibleTopInsets)
                    val geometry = listOf(body.top, body.bottom, insets.contentTopInsets, slot.top + (rail?.height() ?: 0), host.height, shell.height)
                    if (state == 0) baseline = geometry
                    else assertEquals("zero pixels of movement in $form/$state", baseline, geometry)

                    assertEquals(if (spelling == null) View.INVISIBLE else View.VISIBLE, pill.visibility)
                    val fullBand = Rect(origin[0], slot.top, origin[0] + shell.width, body.top)
                    val admitted = android.graphics.Region(insets.touchableRegion).apply {
                        op(fullBand, android.graphics.Region.Op.INTERSECT)
                    }
                    val expected = android.graphics.Region()
                    if (spelling != null) expected.set(requireNotNull(ImeVisibleGeometry.inWindow(pill)))
                    if (rail != null) expected.op(rail, android.graphics.Region.Op.UNION)
                    assertEquals("every transparent pixel passes through in $form/$state", expected, admitted)
                    assertTrue(insets.touchableRegion.contains(body.centerX(), body.centerY()))
                }
            }
        }
    }
    @Test fun numericSpaceActuallyDrawsTextRatherThanMicrophone() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c = owner.get()
            val panel = ImeTypingPanel(c, palette, View(c), {}, {}, { false }, {})
            c.setContentView(panel)
            panel.renderKeyboard(ImeKeyboardLayer.NUMBERS, ImeTypingLanguage.PINYIN, ImeLetterCase.LOWER, "Enter", false)
            layout(panel)
            val texts = mutableListOf<String>()
            panel.findViewWithTag<View>("ime-key-space").draw(object : Canvas() {
                override fun drawText(text: String, x: Float, y: Float, paint: Paint) { texts.add(text) }
            })
            assertTrue(texts.toString(), "空格" in texts)
        }
    }
    @Test fun toolbarAlwaysHasFourSlotsEvenWhenAllToolsRemoved() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c = owner.get(); val prefs = c.getSharedPreferences("openless_ime_ui", 0)
            prefs.edit().clear().apply()
            val header = ImeKeyboardHeader(c, palette, View(c), null, {}, {}, {}, {})
            c.setContentView(header); layout(header, h = 100)
            val hide = header.findViewWithTag<View>("ime-toolbar-hide"); val x = hide.left
            prefs.edit().putString("ime_toolbar_hidden", ImeToolbarConfig.labels.keys.joinToString(",")).apply()
            header.refreshToolbar(); layout(header, h = 100)
            val slots = header.findViewWithTag<ViewGroup>("ime-toolbar-fixed-slots")
            assertEquals(4, slots.childCount); assertEquals(x, hide.left)
            for (i in 0..3) { assertEquals(View.INVISIBLE, slots.getChildAt(i).visibility); assertTrue(slots.getChildAt(i).width > 0) }
            val editor = ImeToolbarEditor(c, palette, prefs, onChanged = {})
            assertEquals(4, editor.findViewWithTag<ViewGroup>("ime-toolbar-slots").childCount)
        }
    }
    @Test fun floatingSpaceVoiceHoldKeepsGestureAndUsesVisibleTargetBounds() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c = owner.get()
            c.getSharedPreferences("openless_ime_ui", 0).edit().clear().putString("ime_keyboard_form", "Floating").putInt("ime_floating_y", 120).putInt("ime_floating_height_dp", 400).apply()
            var release: ImeVoiceSlide.Target? = null
            val header = ImeKeyboardHeader(c, palette, View(c), null, {}, {}, {}, {})
            var starts = 0
            val panel = ImeTypingPanel(c, palette, header, {}, {}, { starts++; true }, {}, onVoiceRelease = { release = it })
            panel.useFlexShell()
            panel.renderKeyboard(ImeKeyboardLayer.LETTERS, ImeTypingLanguage.PINYIN, ImeLetterCase.LOWER, "Enter", false)
            val shell = ImeFlexShell(c, panel)
            val fixed = android.widget.FrameLayout(c).apply {
                addView(shell, android.widget.FrameLayout.LayoutParams(1080, 1400))
            }
            c.setContentView(fixed)
            shadowOf(Looper.getMainLooper()).idle(); layout(shell)
            val before = Rect(shell.touchBounds())
            val voice = panel.findViewWithTag<View>("ime-key-space")
            val p = IntArray(2); val root = IntArray(2); voice.getLocationOnScreen(p); shell.getLocationOnScreen(root)
            val x = p[0] - root[0] + voice.width * panel.scaleX / 2f
            val y = p[1] - root[1] + voice.height * panel.scaleY / 2f
            send(shell, MotionEvent.ACTION_DOWN, x, y)
            shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(600)); layout(shell)
            assertEquals("voice down at $x,$y; voice=${voice.width}x${voice.height}; panel=${panel.width}x${panel.height}", 1, starts)
            val targets = panel.findViewWithTag<ViewGroup>("ime-voice-slide-targets")
            assertNotNull(targets); assertEquals(View.VISIBLE, targets.visibility)
            val target = targets.getChildAt(2); val r = Rect(); assertTrue(target.getGlobalVisibleRect(r))
            send(shell, MotionEvent.ACTION_MOVE, r.exactCenterX() - root[0], r.exactCenterY() - root[1])
            send(shell, MotionEvent.ACTION_UP, r.exactCenterX() - root[0], r.exactCenterY() - root[1])
            assertEquals(ImeVoiceSlide.Target.TRANSLATE, release); assertEquals(before, shell.touchBounds())
        }
    }
    @Test fun horizontalCandidatesReuseViewportSlotsAndReachEveryLongListItem() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c = owner.get(); var selected = -1
            val strip = ImeCandidateStrip(c, palette, false)
            c.setContentView(strip)
            strip.submit((0 until 600).map { index -> ImeCandidateStrip.Item("候选${index}文字", { selected = index }) }, composition = "test", displayFrame = true)
            layout(strip, w = 600, h = 100); layout(strip, w = 600, h = 100)
            val scroll = strip.findViewWithTag<HorizontalScrollView>("ime-candidate-horizontal-scroll")
            fun textCount(v: View): Int = (if (v is TextView) 1 else 0) + if (v is ViewGroup) (0 until v.childCount).sumOf { textCount(v.getChildAt(it)) } else 0
            val initial = textCount(strip)
            assertTrue("only viewport slots: $initial", initial < 30)
            assertTrue("do not shape all 600 items on submit", strip.measuredRowCount in 1..20)
            for (index in listOf(0, 129, 350, 599)) {
                // Advance through the viewport in finger-sized steps, growing the logical track
                // in place without materializing the candidates passed along the way.
                repeat(if (index == 0) 0 else 200) {
                    if (strip.findViewWithTag<View>("ime-cand-$index") == null) {
                        scroll.scrollBy(scroll.width / 2, 0)
                        layout(strip, w = 600, h = 100)
                    }
                }
                val view = strip.findViewWithTag<TextView>("ime-cand-$index")
                assertNotNull("reachable $index", view); view.performClick(); assertEquals(index, selected)
            }
            assertTrue(textCount(strip).toString(), textCount(strip) <= initial + 4)
        }
    }
    @Test fun voiceTargetsRespectScaledTranslatedRectangleAndOutsideIsNotAnAction() {
        val slide = ImeVoiceSlide(); slide.start(900f)
        fun move(x: Float, y: Float) = slide.moveInTargets(x, y, 120f, 400f, 720f, 460f)
        assertEquals(ImeVoiceSlide.Target.NORMAL, move(500f, 461f))
        assertEquals(ImeVoiceSlide.Target.POLISH, move(219f, 430f))
        assertEquals(ImeVoiceSlide.Target.CANCEL, move(420f, 430f))
        assertEquals(ImeVoiceSlide.Target.TRANSLATE, move(620f, 430f))
        assertEquals(ImeVoiceSlide.Target.CANCEL, move(800f, 430f))
        assertEquals(ImeVoiceSlide.Target.CANCEL, slide.finish())
    }
}
