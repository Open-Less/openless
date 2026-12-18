package com.openless.app.mainui.components

import android.app.Activity
import android.view.MotionEvent
import android.view.View
import android.widget.FrameLayout
import android.widget.LinearLayout
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.util.ReflectionHelpers

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], manifest = Config.NONE, qualifiers = "w400dp-h800dp-mdpi")
class NativeRemovalMotionTest {
    private fun layout(view: View) {
        view.measure(View.MeasureSpec.makeMeasureSpec(300, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(0, View.MeasureSpec.UNSPECIFIED))
        view.layout(0, 0, 300, view.measuredHeight)
    }
    private fun list(a: Activity): LinearLayout = LinearLayout(a).apply {
        orientation = LinearLayout.VERTICAL
        repeat(3) { addView(LinearLayout(a).apply {
            addView(View(a), LinearLayout.LayoutParams(-1, 52))
        }, LinearLayout.LayoutParams(-1, -2)) }
    }
    @Test fun rowFadesBeforeRealHeightCollapsesAndSurvivorsMoveWithoutRecreationOrOverlap() {
        Robolectric.buildActivity(Activity::class.java).setup().visible().use { owner ->
            val a = owner.get(); val list = list(a)
            a.setContentView(FrameLayout(a).apply { addView(list, FrameLayout.LayoutParams(300, -2)) }); layout(list)
            val first = list.getChildAt(0); val survivor = list.getChildAt(1); val last = list.getChildAt(2)
            var completed = 0
            val removal = NativeRowRemovalAnimator(list)
            removal.remove(listOf(first)) { completed++ }
            val motion = ReflectionHelpers.getField<android.animation.ValueAnimator>(removal, "animation")
            motion.currentPlayTime = 100; layout(list)
            assertTrue(first.alpha < 0.5f); assertEquals(52, first.height); assertEquals(52, survivor.top)
            var previous = list.height
            for (ms in 140L..340L step 20L) {
                motion.currentPlayTime = ms; layout(list)
                assertTrue(list.height <= previous); previous = list.height
                assertEquals(first.bottom, survivor.top); assertEquals(survivor.bottom, last.top)
                assertSame(survivor, list.getChildAt(1)); assertEquals(0, completed)
            }
            motion.currentPlayTime = 360; motion.end(); layout(list)
            assertEquals(1, completed); assertEquals(2, list.childCount)
            assertSame(survivor, list.getChildAt(0)); assertEquals(0, survivor.top)
            assertEquals(104, list.height)
        }
    }
    @Test fun batchCollapseIsSynchronizedAndClosingCannotInvokeOldCompletion() {
        Robolectric.buildActivity(Activity::class.java).setup().visible().use { owner ->
            val a = owner.get(); val list = list(a)
            a.setContentView(FrameLayout(a).apply { addView(list, FrameLayout.LayoutParams(300, -2)) }); layout(list)
            val first = list.getChildAt(0); val last = list.getChildAt(2)
            var done = 0
            val removal = NativeRowRemovalAnimator(list)
            removal.remove(listOf(first, last)) { done++ }
            val animation = ReflectionHelpers.getField<android.animation.ValueAnimator>(removal, "animation")
            animation.currentPlayTime = 200; layout(list)
            assertEquals(first.height, last.height); assertTrue(first.height < 52)
            removal.close(); animation.currentPlayTime = 360; layout(list)
            assertEquals(0, done); assertEquals(3, list.childCount); assertEquals(52, first.height); assertEquals(1f, first.alpha)
        }
    }
    @Test fun reducedMotionAppliesOnlyTheConfirmedRemovalWithoutStartingAnimator() {
        val a = Robolectric.buildActivity(Activity::class.java).setup().get(); val list = list(a); layout(list)
        val survivor = list.getChildAt(1); var done = 0
        val removal = NativeRowRemovalAnimator(list) { false }
        removal.remove(listOf(list.getChildAt(0))) { done++ }
        assertFalse(removal.running); assertEquals(1, done); assertSame(survivor, list.getChildAt(0))
    }
    @Test fun dockPressReleaseAndCancelHaveBoundedContentFeedbackAndDoNotResizeCapsule() {
        Robolectric.buildActivity(Activity::class.java).setup().visible().use { owner ->
            val a = owner.get(); var clicks = 0
            val dock = FloatingMainDock(a, DockLabels("Home", "History", "Words", "Settings", "Style", "Mine", "Market", "Translate"), { clicks++ }, {})
            a.setContentView(FrameLayout(a).apply { addView(dock, FrameLayout.LayoutParams(300, 56)) }); layout(dock)
            val button = (dock.getChildAt(0) as LinearLayout).getChildAt(1) as NativeDockItem
            val bounds = dock.displayedLens()
            fun send(action: Int) {
                val event = MotionEvent.obtain(0, 100, action, button.width / 2f, 20f, 0)
                button.dispatchTouchEvent(event); event.recycle()
            }
            send(MotionEvent.ACTION_DOWN)
            ReflectionHelpers.getField<android.animation.ValueAnimator>(button, "pressMotion").currentPlayTime = 80
            assertEquals(0.92f, button.pressScale, 0.001f); assertEquals(bounds, dock.displayedLens())
            send(MotionEvent.ACTION_CANCEL)
            ReflectionHelpers.getField<android.animation.ValueAnimator>(button, "pressMotion").currentPlayTime = 160
            assertEquals(1f, button.pressScale, 0.001f); assertEquals(0, clicks)
            send(MotionEvent.ACTION_DOWN)
            ReflectionHelpers.getField<android.animation.ValueAnimator>(button, "pressMotion").currentPlayTime = 80
            send(MotionEvent.ACTION_UP)
            val release = ReflectionHelpers.getField<android.animation.ValueAnimator>(button, "pressMotion")
            for (ms in 0L..240L step 20L) {
                release.currentPlayTime = ms
                assertTrue(button.pressScale in 0.919f..1.016f)
                assertEquals(bounds, dock.displayedLens())
            }
            assertEquals(1f, button.pressScale, 0.001f)
            dock.bind(MainDestination.SETTINGS)
            val slide = ReflectionHelpers.getField<android.animation.ValueAnimator>(dock, "lens")
            assertEquals(340L, slide.duration)
            var x = checkNotNull(dock.displayedLens()).left
            for (ms in 0L..340L step 20L) {
                slide.currentPlayTime = ms
                val frame = checkNotNull(dock.displayedLens())
                assertTrue(frame.left >= x); x = frame.left
                assertTrue(dock.feedbackBounds(0).contains(frame))
            }
        }
    }
}
