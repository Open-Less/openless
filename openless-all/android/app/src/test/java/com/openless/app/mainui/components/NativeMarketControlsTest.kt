package com.openless.app.mainui.components

import android.app.Activity
import android.view.MotionEvent
import android.view.View
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], manifest = Config.NONE, qualifiers = "w400dp-h800dp-mdpi")
class NativeMarketControlsTest {
    private fun event(view: NativeMarketScrollView, action: Int, x: Float, y: Float) {
        val event = MotionEvent.obtain(0, 100, action, x, y, 0)
        view.onTouchEvent(event); event.recycle()
    }
    @Test fun pullCancelNeverRefreshesAndAFullReleaseCommitsExactlyOnce() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            var refreshes = 0; var progress = 0f
            val scroll = NativeMarketScrollView(owner.get()).apply {
                refreshAllowed = { true }; refresh = { refreshes++ }; pullChanged = { progress = it }
            }
            event(scroll, MotionEvent.ACTION_DOWN, 200f, 100f)
            event(scroll, MotionEvent.ACTION_MOVE, 200f, 200f)
            assertEquals(1f, progress)
            event(scroll, MotionEvent.ACTION_CANCEL, 200f, 200f)
            assertEquals(0, refreshes); assertEquals(0f, progress)
            event(scroll, MotionEvent.ACTION_DOWN, 200f, 100f)
            event(scroll, MotionEvent.ACTION_MOVE, 200f, 200f)
            event(scroll, MotionEvent.ACTION_UP, 200f, 200f)
            event(scroll, MotionEvent.ACTION_UP, 200f, 200f)
            assertEquals(1, refreshes)
        }
    }
    @Test fun horizontalAndDisabledGesturesCannotBecomePullRefresh() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            var allowed = true; var count = 0
            val scroll = NativeMarketScrollView(owner.get()).apply { refreshAllowed = { allowed }; refresh = { count++ } }
            event(scroll, MotionEvent.ACTION_DOWN, 20f, 100f)
            event(scroll, MotionEvent.ACTION_MOVE, 300f, 102f)
            event(scroll, MotionEvent.ACTION_UP, 300f, 102f)
            allowed = false
            event(scroll, MotionEvent.ACTION_DOWN, 200f, 100f)
            event(scroll, MotionEvent.ACTION_MOVE, 200f, 250f)
            event(scroll, MotionEvent.ACTION_UP, 200f, 250f)
            assertEquals(0, count)
        }
    }
    @Test @org.robolectric.annotation.GraphicsMode(org.robolectric.annotation.GraphicsMode.Mode.NATIVE)
    fun bottomSearchHasFixedHeightAndClearKeepsTheSameInputWithoutSavingDrafts() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val values = mutableListOf<String>()
            val bar = NativeMarketSearchBar(owner.get(), "", MainUiTheme.light(), values::add)
            fun layout() {
                bar.measure(View.MeasureSpec.makeMeasureSpec(288, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(0, View.MeasureSpec.UNSPECIFIED))
                bar.layout(0, 0, 288, bar.measuredHeight)
            }
            layout(); assertEquals(48, bar.height)
            val field = bar.field; assertFalse(field.isSaveEnabled)
            field.setText("Search"); layout(); assertEquals(48, bar.height)
            val close = bar.getChildAt(1)
            assertTrue(close is android.widget.ImageButton); assertEquals(48, close.width); assertEquals(48, close.height)
            val clear = (bar.getChildAt(0) as android.view.ViewGroup).getChildAt(2)
            assertTrue(clear is android.widget.ImageButton); assertNull(clear.background)
            close.performClick(); layout(); assertEquals(48, bar.height)
            assertSame(field, bar.field); assertTrue(field.text.isEmpty())
            assertEquals(listOf("Search", ""), values)
        }
    }
}
