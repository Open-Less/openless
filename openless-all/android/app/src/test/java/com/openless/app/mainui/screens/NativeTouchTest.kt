package com.openless.app.mainui.screens

import android.os.Looper
import android.os.SystemClock
import android.view.MotionEvent
import android.view.View
import org.junit.Assert.assertTrue
import org.robolectric.Shadows.shadowOf

/** Do not replace with performClick: that bypasses the clickable flag and touch dispatch. */
internal fun touchControl(view: View) {
    view.measure(View.MeasureSpec.makeMeasureSpec(360, View.MeasureSpec.EXACTLY),
        View.MeasureSpec.makeMeasureSpec(60, View.MeasureSpec.EXACTLY))
    view.layout(0, 0, 360, 60)
    val now = SystemClock.uptimeMillis()
    for (action in listOf(MotionEvent.ACTION_DOWN, MotionEvent.ACTION_UP)) {
        val event = MotionEvent.obtain(now, now + 10, action, 310f, 30f, 0)
        try { assertTrue("Touch was not consumed: ${view.contentDescription}", view.dispatchTouchEvent(event)) }
        finally { event.recycle() }
    }
    shadowOf(Looper.getMainLooper()).idle()
}
