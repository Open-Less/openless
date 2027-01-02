package com.openless.app

import android.app.Activity
import android.content.Context
import android.graphics.Color
import android.graphics.drawable.ColorDrawable
import android.os.Looper
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import android.widget.HorizontalScrollView
import android.widget.LinearLayout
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
@Config(sdk = [28], qualifiers = "w1080dp-h1920dp")
class ImeRequestedInteractionUpgradeTest {
    private fun layout(view: View, width: Int = 1080, height: Int = 960) {
        view.measure(View.MeasureSpec.makeMeasureSpec(width, View.MeasureSpec.EXACTLY),
            View.MeasureSpec.makeMeasureSpec(height, View.MeasureSpec.EXACTLY))
        view.layout(0, 0, width, height)
    }
    private fun header(c: Context) = ImeKeyboardHeader(c, ImePalette.resolve(false), View(c), null, {}, {}, {}, {})
    private fun descendants(v: View): List<View> = listOf(v) +
        if (v is ViewGroup) (0 until v.childCount).flatMap { descendants(v.getChildAt(it)) } else emptyList()

    @Test fun fourToolbarSlotsNeverScrollAndKeepIdleHideWithinNarrowWidths() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c = owner.get()
            c.getSharedPreferences("openless_ime_ui", 0).edit().clear()
                .putString("ime_toolbar_hidden", "").commit()
            val bar = header(c); c.setContentView(bar)
            for (width in listOf(280, 720, 1080)) {
                layout(bar, width, 90)
                val slots = bar.findViewWithTag<LinearLayout>("ime-toolbar-fixed-slots")
                assertEquals(4, slots.childCount)
                assertFalse(descendants(bar).any { it is HorizontalScrollView })
                val hide = bar.findViewWithTag<View>("ime-toolbar-hide")
                assertEquals(View.VISIBLE, hide.visibility)
                assertTrue(hide.left >= slots.right)
                assertTrue(hide.right <= bar.width - bar.paddingRight)
                for (i in 0 until slots.childCount) {
                    val key = slots.getChildAt(i)
                    assertTrue(key.width > 0)
                    assertTrue(key.right <= slots.width)
                }
            }
        }
    }

    @Test fun candidateChipsHaveInsetAndPersistentRoundedFillInBothThemes() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c = owner.get()
            for (dark in listOf(false, true)) {
                val strip = ImeCandidateStrip(c, ImePalette.resolve(dark), false)
                c.setContentView(strip)
                strip.submit(listOf(ImeCandidateStrip.Item("你好", {}), ImeCandidateStrip.Item("你们", {})), null, "", displayFrame = true)
                layout(strip, 720, 90)
                assertTrue(strip.paddingLeft > 0)
                for (i in 0..1) {
                    val chip = strip.findViewWithTag<TextView>("ime-cand-$i")
                    assertTrue(chip.paddingLeft > 0)
                    assertNotNull(chip.background.current)
                    assertFalse(chip.background.current is ColorDrawable && (chip.background.current as ColorDrawable).color == Color.TRANSPARENT)
                }
            }
        }
    }

    @Test fun pinyinEditingUsesWholeRowLargerTextTightPaddingAndRestoresHeader() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c = owner.get(); val bar = header(c)
            val panel = ImeTypingPanel(c, ImePalette.resolve(false), bar, {}, {}, { false }, {})
            c.setContentView(panel)
            panel.renderKeyboard(ImeKeyboardLayer.LETTERS, ImeTypingLanguage.PINYIN, ImeLetterCase.LOWER, "Enter", false)
            panel.submitCandidates(listOf(ImeTypingPanel.Candidate("你好", {})), "nihao", displayFrame = true)
            layout(panel)
            val label = panel.findViewWithTag<TextView>("ime-cand-preedit")
            val pill = panel.findViewWithTag<View>("ime-preedit-pill")
            val body = panel.findViewWithTag<View>("ime-keyboard-body")
            val compactSize = label.textSize; val bodyTop = body.top
            assertEquals((12 * c.resources.displayMetrics.density).toInt(), label.paddingLeft)
            assertEquals(label.paddingLeft, label.paddingRight)
            pill.performClick(); layout(panel)
            assertEquals(View.INVISIBLE, bar.visibility)
            assertTrue(label.textSize > compactSize)
            assertTrue(pill.width >= panel.width * .97f)
            assertEquals(bodyTop, body.top)
            panel.submitCandidates(emptyList(), null, displayFrame = true); layout(panel)
            assertEquals(View.VISIBLE, bar.visibility)
            assertEquals(compactSize, label.textSize, .01f)
            assertEquals(View.INVISIBLE, pill.visibility)
        }
    }

    @Test fun dockedPinyinOverhangIsTouchableButNeverResizesHost() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c = owner.get()
            c.getSharedPreferences("openless_ime_ui", 0).edit().clear().commit()
            val panel = ImeTypingPanel(c, ImePalette.resolve(false), header(c), {}, {}, { false }, {})
            val raised = android.widget.LinearLayout(c).apply { addView(panel, android.widget.LinearLayout.LayoutParams(-1, 600)) }
            panel.useFlexShell()
            panel.renderKeyboard(ImeKeyboardLayer.LETTERS, ImeTypingLanguage.PINYIN, ImeLetterCase.LOWER, "Enter", false)
            val shell = ImeFlexShell(c, raised).apply { attachOverlay(panel.preeditHeadroom) }
            val host = ImeSurfaceHost(c).apply { render(shell, null) }
            c.setContentView(host); imePresentationFrame(); layout(host)
            val service = Robolectric.buildService(OpenLessImeService::class.java).get()
            fun field(name: String, value: Any) = OpenLessImeService::class.java.getDeclaredField(name).apply { isAccessible = true }.set(service, value)
            field("flexShell", shell); field("typingPanel", panel)
            field("surfaceHost", host)
            for (name in listOf("mInputFrame", "mCandidatesFrame"))
                android.inputmethodservice.InputMethodService::class.java.getDeclaredField(name).apply { isAccessible = true }.set(service, android.widget.FrameLayout(c))
            fun insets(): android.inputmethodservice.InputMethodService.Insets = android.inputmethodservice.InputMethodService.Insets().also { service.onComputeInsets(it) }
            val initial = insets().contentTopInsets
            val headroom = panel.preeditHeadroom
            val location = IntArray(2); headroom.getLocationInWindow(location)
            assertEquals(location[1] + headroom.height, initial)
            panel.submitCandidates(listOf(ImeTypingPanel.Candidate("你好", {})), "nihao", displayFrame = true)
            layout(host)
            val pill = headroom.findViewWithTag<View>("ime-preedit-pill")
            pill.getLocationInWindow(location)
            val active = insets()
            assertEquals(initial, active.contentTopInsets)
            assertEquals(initial, active.visibleTopInsets)
            assertTrue(active.touchableRegion.contains(location[0] + pill.width / 2, location[1] + pill.height / 2))
            pill.performClick(); layout(host)
            assertEquals(initial, insets().contentTopInsets)
        }
    }

    @Test fun spaceIsSlightlySmallerWithoutChangingBottomRowActions() {
        val row = ImeKeyboardLayouts.rows(ImeKeyboardLayer.LETTERS, ImeTypingLanguage.PINYIN, ImeLetterCase.LOWER, "Enter").last()
        assertEquals(3.0f, row.single { it.action == ImeKeyAction.Space }.weight, .001f)
        assertEquals(1.6f, row.single { it.action == ImeKeyAction.Enter }.weight, .001f)
        assertEquals(listOf("mode_symbols", "language", "bottom_comma", "space", "bottom_period", "mode_numbers", "enter"), row.map { it.id })
    }

    private fun voiceRelease(target: ImeVoiceSlide.Target, cancel: Boolean = false, returnToOrigin: Boolean = false) {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c = owner.get()
            c.getSharedPreferences("openless_ime_ui", 0).edit().clear().commit()
            val bar = header(c); val releases = mutableListOf<ImeVoiceSlide.Target>(); var starts = 0
            val feedback = mutableListOf<ImeFeedbackIntent>()
            val panel = ImeTypingPanel(c, ImePalette.resolve(false), bar, {}, {}, { starts++; true }, {},
                onVoiceRelease = { releases += it }, onSemanticFeedback = { feedback += it })
            val fixed = android.widget.FrameLayout(c).apply {
                addView(panel, android.widget.FrameLayout.LayoutParams(1080, 960))
            }
            panel.renderKeyboard(ImeKeyboardLayer.LETTERS, ImeTypingLanguage.PINYIN, ImeLetterCase.LOWER, "Enter", false)
            c.setContentView(fixed)
            imePresentationFrame(); imePresentationFrame()
            val voice = panel.findViewWithTag<View>("ime-key-space")
            val origin = IntArray(2); voice.getLocationOnScreen(origin)
            val y = origin[1] + voice.height / 2f
            val x = origin[0] + voice.width / 2f
            fun touch(action: Int, rawX: Float, rawY: Float) {
                val now = android.os.SystemClock.uptimeMillis()
                val e = MotionEvent.obtain(now, now, action, rawX, rawY, 0)
                val location = IntArray(2); panel.getLocationOnScreen(location)
                e.offsetLocation(-location[0].toFloat(), -location[1].toFloat())
                assertTrue("voice consumes action $action", panel.dispatchTouchEvent(e)); e.recycle()
            }
            assertTrue("voice attached", voice.isAttachedToWindow)
            assertTrue("voice shown", voice.isShown)
            touch(MotionEvent.ACTION_DOWN, x, y)
            shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(android.view.ViewConfiguration.getLongPressTimeout().toLong() + 50))
            assertEquals("voice=${voice.width}x${voice.height}, shown=${voice.isShown}, attached=${voice.isAttachedToWindow}", 1, starts)
            imePresentationFrame()
            fun targetPoint(): Pair<Float, Float> {
                val row = panel.findViewWithTag<LinearLayout>("ime-voice-slide-targets")
                val rect = android.graphics.Rect()
                assertTrue(row.getChildAt(target.ordinal - 1).getGlobalVisibleRect(rect))
                return rect.exactCenterX() to rect.exactCenterY()
            }
            if (target != ImeVoiceSlide.Target.NORMAL) {
                val point = targetPoint()
                touch(MotionEvent.ACTION_MOVE, point.first, point.second)
                val targets = panel.findViewWithTag<LinearLayout>("ime-voice-slide-targets")
                assertEquals(View.VISIBLE, targets.visibility)
                assertEquals(listOf(target.ordinal - 1), (0 until targets.childCount).filter { targets.getChildAt(it).isSelected })
                val before = feedback.size
                touch(MotionEvent.ACTION_MOVE, point.first, point.second + 1f)
                assertEquals("no repeated haptic within one target", before, feedback.size)
                assertEquals(listOf(ImeFeedbackIntent.FUNCTION, when (target) {
                    ImeVoiceSlide.Target.CANCEL -> ImeFeedbackIntent.DANGER
                    ImeVoiceSlide.Target.POLISH -> ImeFeedbackIntent.LOCK
                    ImeVoiceSlide.Target.HOLD -> ImeFeedbackIntent.LOCK
                    else -> ImeFeedbackIntent.SELECTION
                }), feedback)
            }
            if (returnToOrigin) touch(MotionEvent.ACTION_MOVE, x, y)
            if (cancel) touch(MotionEvent.ACTION_CANCEL, x, y)
            else if (target == ImeVoiceSlide.Target.NORMAL || returnToOrigin) touch(MotionEvent.ACTION_UP, x, y)
            else {
                val point = targetPoint()
                touch(MotionEvent.ACTION_UP, point.first, point.second)
            }
            panel.cancelInteractions()
            panel.findViewWithTag<View>("ime-voice-slide-targets")?.let { assertEquals(View.GONE, it.visibility) }
            assertEquals(listOf(if (cancel) ImeVoiceSlide.Target.CANCEL else if (returnToOrigin) ImeVoiceSlide.Target.NORMAL else target), releases)
        }
    }
    @Test fun heldVoiceNormalRelease() = voiceRelease(ImeVoiceSlide.Target.NORMAL)
    @Test fun heldVoiceCancelRegionRelease() = voiceRelease(ImeVoiceSlide.Target.CANCEL)
    @Test fun heldVoiceTranslateRegionRelease() = voiceRelease(ImeVoiceSlide.Target.TRANSLATE)
    @Test fun heldVoicePolishRegionRelease() = voiceRelease(ImeVoiceSlide.Target.POLISH)
    @Test fun heldVoiceHoldRegionRelease() = voiceRelease(ImeVoiceSlide.Target.HOLD)
    @Test fun heldVoiceCancelBoundaryOverridesTranslateExactlyOnce() = voiceRelease(ImeVoiceSlide.Target.TRANSLATE, cancel = true)
    @Test fun heldVoiceReturningToOriginRestoresNormal() = voiceRelease(ImeVoiceSlide.Target.POLISH, returnToOrigin = true)
}
