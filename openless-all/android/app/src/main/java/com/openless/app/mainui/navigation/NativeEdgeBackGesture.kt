package com.openless.app.mainui.navigation

import android.view.MotionEvent
import android.view.VelocityTracker
import android.view.View
import android.view.ViewConfiguration
import com.openless.app.mainui.components.dp
import kotlin.math.abs

/** One Activity-level arbiter. CANCEL can only roll back; a gesture can pop at most once. */
internal class NativeEdgeBackGesture(
    private val stage: View,
    private val allowed: () -> Boolean,
    private val pop: () -> Unit
) {
    private var tracker: VelocityTracker? = null
    private var candidate = false
    private var dragging = false
    private var settling = false
    private var startX = 0f
    private var startY = 0f
    private val slop = ViewConfiguration.get(stage.context).scaledTouchSlop

    fun dispatch(event: MotionEvent, child: (MotionEvent) -> Boolean): Boolean {
        if (settling) return true
        if (event.actionMasked == MotionEvent.ACTION_DOWN) {
            reset()
            candidate = allowed() && event.x <= stage.context.dp(28f)
            startX = event.x; startY = event.y
            if (candidate) tracker = VelocityTracker.obtain()
        }
        if (!candidate) return child(event)
        tracker?.addMovement(event)
        val dx = event.x - startX
        val dy = event.y - startY
        when (event.actionMasked) {
            MotionEvent.ACTION_MOVE -> {
                if (!allowed() || event.pointerCount != 1) {
                    val owned = dragging
                    release()
                    if (owned) settle(false)
                    return if (owned) true else child(event)
                }
                if (!dragging && abs(dy) > slop && abs(dy) > abs(dx)) {
                    reset()
                    return child(event)
                }
                if (!dragging && dx > slop && dx > abs(dy)) {
                    dragging = true
                    stage.animate().cancel()
                    val cancel = MotionEvent.obtain(event).apply { action = MotionEvent.ACTION_CANCEL }
                    child(cancel); cancel.recycle()
                }
                if (dragging) {
                    stage.translationX = dx.coerceIn(0f, stage.width.toFloat())
                    return true
                }
            }
            MotionEvent.ACTION_UP -> {
                val owned = dragging
                tracker?.computeCurrentVelocity(1000)
                val commit = owned && allowed() && (dx > stage.width * 0.35f ||
                    (dx > stage.context.dp(48f) && (tracker?.xVelocity ?: 0f) > stage.context.dp(700f)))
                release()
                if (owned) { settle(commit); return true }
            }
            MotionEvent.ACTION_CANCEL, MotionEvent.ACTION_POINTER_DOWN -> {
                val owned = dragging
                release()
                if (owned) { settle(false); return true }
            }
        }
        return child(event)
    }

    private fun release() {
        tracker?.recycle(); tracker = null
        candidate = false; dragging = false
    }
    private fun settle(commit: Boolean) {
        settling = true
        fun finish() {
            if (!settling) return
            // Keep the gate closed while pop synchronously swaps the route.
            if (commit) pop()
            stage.translationX = 0f
            settling = false
        }
        if (!stage.isAttachedToWindow || !android.animation.ValueAnimator.areAnimatorsEnabled()) finish()
        else stage.animate().translationX(if (commit) stage.width.toFloat() else 0f)
            .setDuration(if (commit) 180L else 220L)
            .setInterpolator(android.view.animation.PathInterpolator(.22f, 1f, .36f, 1f))
            .withEndAction { finish() }.start()
    }
    fun reset() {
        release()
        settling = false
        stage.animate().withEndAction(null).cancel()
        stage.translationX = 0f
    }
}
