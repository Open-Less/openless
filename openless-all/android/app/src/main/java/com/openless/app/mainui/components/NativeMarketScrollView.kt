package com.openless.app.mainui.components

import android.content.Context
import android.view.MotionEvent
import android.view.ViewConfiguration
import android.widget.ScrollView
import kotlin.math.abs

/** Single vertical pull owner; normal scrolling, horizontal controls and CANCEL never submit refresh. */
class NativeMarketScrollView(context: Context) : ScrollView(context) {
    var refreshAllowed: () -> Boolean = { false }
    var pullChanged: (Float) -> Unit = {}
    var refresh: () -> Unit = {}
    private var candidate = false
    private var owned = false
    private var x = 0f
    private var y = 0f
    private val slop = ViewConfiguration.get(context).scaledTouchSlop
    private val threshold get() = context.dp(72f)
    override fun onInterceptTouchEvent(event: MotionEvent): Boolean {
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                candidate = scrollY == 0 && refreshAllowed(); owned = false; x = event.x; y = event.y
            }
            MotionEvent.ACTION_MOVE -> {
                val dx = event.x - x; val dy = event.y - y
                if (candidate && !owned && abs(dx) > slop && abs(dx) > abs(dy)) candidate = false
                if (candidate && event.pointerCount == 1 && scrollY == 0 && refreshAllowed() && dy > slop && dy > abs(dx)) {
                    owned = true; return true
                }
            }
            MotionEvent.ACTION_CANCEL, MotionEvent.ACTION_UP, MotionEvent.ACTION_POINTER_DOWN -> if (!owned) candidate = false
        }
        return super.onInterceptTouchEvent(event)
    }
    override fun onTouchEvent(event: MotionEvent): Boolean {
        if (event.actionMasked == MotionEvent.ACTION_DOWN) {
            candidate = scrollY == 0 && refreshAllowed(); owned = false; x = event.x; y = event.y
        }
        if (candidate && event.actionMasked == MotionEvent.ACTION_MOVE && event.pointerCount == 1 &&
            event.y - y > slop && event.y - y > abs(event.x - x) && scrollY == 0 && refreshAllowed()) owned = true
        if (!owned) return super.onTouchEvent(event)
        when (event.actionMasked) {
            MotionEvent.ACTION_MOVE -> {
                if (event.pointerCount != 1 || !refreshAllowed()) { candidate = false; owned = false; pullChanged(0f) }
                else pullChanged(((event.y - y) / threshold).coerceIn(0f, 1f))
            }
            MotionEvent.ACTION_UP -> {
                val commit = candidate && event.y - y >= threshold && refreshAllowed()
                candidate = false; owned = false
                if (commit) refresh()
                pullChanged(0f)
            }
            MotionEvent.ACTION_CANCEL, MotionEvent.ACTION_POINTER_DOWN -> { candidate = false; owned = false; pullChanged(0f) }
        }
        return true
    }
    override fun onDetachedFromWindow() { candidate = false; owned = false; pullChanged(0f); super.onDetachedFromWindow() }
}
