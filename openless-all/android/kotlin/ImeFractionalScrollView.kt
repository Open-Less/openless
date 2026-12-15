package com.openless.app

import android.content.Context
import android.view.MotionEvent
import android.widget.HorizontalScrollView

/** Keep Android's native interception, fling, accessibility and child CANCEL semantics.
 * Feed cumulative integer displacement rather than rounding every independent MOVE. */
internal class ImeFractionalScrollView(context: Context) : HorizontalScrollView(context) {
    // A running platform fling intercepts the next DOWN and consumes the first tap.
    // The candidate viewport must be selectable as soon as the finger lifts.
    override fun fling(velocityX: Int) = Unit

    private val motion = ImeFractionalMotion()
    private var lastRaw = 0f
    private var dispatched = 0f
    override fun dispatchTouchEvent(event: MotionEvent): Boolean {
        if (event.actionMasked == MotionEvent.ACTION_DOWN || event.pointerCount != 1) {
            motion.reset(); lastRaw = event.x; dispatched = event.x
        } else {
            dispatched += motion.consume(event.x-lastRaw)
            lastRaw = event.x
        }
        val adjusted = MotionEvent.obtain(event)
        adjusted.offsetLocation(dispatched-event.x,0f)
        return try { super.dispatchTouchEvent(adjusted) } finally {
            adjusted.recycle()
            if(event.actionMasked == MotionEvent.ACTION_CANCEL || event.actionMasked == MotionEvent.ACTION_UP) motion.reset()
        }
    }
}
