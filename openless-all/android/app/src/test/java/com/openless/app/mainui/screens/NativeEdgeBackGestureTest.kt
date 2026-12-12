package com.openless.app.mainui.screens

import android.view.MotionEvent
import android.view.View
import com.openless.app.mainui.navigation.NativeEdgeBackGesture
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], manifest = Config.NONE, qualifiers = "mdpi")
class NativeEdgeBackGestureTest {
    @Test fun followsFingerAndCancelNeverPopsWhileUpPopsExactlyOneLevel() {
        val stage = View(RuntimeEnvironment.getApplication()).apply { layout(0, 0, 393, 852) }
        var pops = 0
        val childEvents = mutableListOf<Int>()
        val gesture = NativeEdgeBackGesture(stage, { true }, { pops++ })
        fun send(action: Int, x: Float, y: Float = 300f) {
            val event = MotionEvent.obtain(0, 100, action, x, y, 0)
            gesture.dispatch(event) { childEvents += it.actionMasked; true }
            event.recycle()
        }
        send(MotionEvent.ACTION_DOWN, 5f)
        send(MotionEvent.ACTION_MOVE, 239f)
        assertEquals(234f, stage.translationX)
        assertTrue(childEvents.contains(MotionEvent.ACTION_CANCEL))
        send(MotionEvent.ACTION_CANCEL, 239f)
        assertEquals(0, pops)
        assertEquals(0f, stage.translationX)
        send(MotionEvent.ACTION_DOWN, 5f)
        send(MotionEvent.ACTION_MOVE, 239f)
        send(MotionEvent.ACTION_UP, 239f)
        assertEquals(1, pops)
        send(MotionEvent.ACTION_UP, 239f)
        assertEquals(1, pops)
    }
    @Test fun verticalScrollingNonEdgeTouchesAndBusyPagesDoNotOwnGestures() {
        val stage = View(RuntimeEnvironment.getApplication()).apply { layout(0, 0, 393, 852) }
        var allowed = true
        var pops = 0
        val gesture = NativeEdgeBackGesture(stage, { allowed }, { pops++ })
        fun sequence(x: Float, vertical: Boolean = false) {
            listOf(MotionEvent.ACTION_DOWN, MotionEvent.ACTION_MOVE, MotionEvent.ACTION_UP).forEachIndexed { i, action ->
                val event = MotionEvent.obtain(0, 100, action, x + if (vertical || i == 0) 0 else 240,
                    300f + if (vertical && i > 0) 240 else 0, 0)
                gesture.dispatch(event) { true }; event.recycle()
            }
        }
        sequence(50f)
        sequence(5f, vertical = true)
        allowed = false
        sequence(5f)
        assertEquals(0, pops)
        assertEquals(0f, stage.translationX)
    }
}
