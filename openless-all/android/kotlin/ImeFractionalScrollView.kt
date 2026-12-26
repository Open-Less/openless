package com.openless.app

import android.content.Context
import android.os.Handler
import android.os.Looper
import android.view.MotionEvent
import android.view.VelocityTracker
import android.view.View
import android.view.ViewConfiguration
import android.widget.HorizontalScrollView
import android.widget.OverScroller
import kotlin.math.abs
import kotlin.math.roundToInt

/** Pure bounds for the candidate strip's conservative fling. */
internal object ImeCandidateFling {
    /** Never fling faster than this, however hard the platform allows. */
    const val MAX_VELOCITY_PX_PER_SEC = 4000

    fun clampVelocity(velocityPxPerSec: Int, minVelocity: Int, platformMax: Int): Int {
        val ceiling = when {
            platformMax <= 0 -> MAX_VELOCITY_PX_PER_SEC
            else -> minOf(platformMax, MAX_VELOCITY_PX_PER_SEC)
        }
        if (abs(velocityPxPerSec) < minVelocity.coerceAtLeast(1)) return 0
        return velocityPxPerSec.coerceIn(-ceiling, ceiling)
    }

    /** Inclusive physical scroll range; empty walks (narrow band / RTL) collapse to 0. */
    fun scrollRange(childWidth: Int, viewportWidth: Int, padding: Int): IntRange {
        val max = (childWidth - viewportWidth + padding).coerceAtLeast(0)
        return 0..max
    }
}

/** Keep Android's native interception, accessibility and child CANCEL semantics.
 * Feed cumulative integer displacement rather than rounding every independent MOVE.
 *
 * A conservative, bounded fling runs on our own [OverScroller] instead of the
 * platform one: it is capped in velocity, clamped to the real range (no blank
 * tail), and abortable from every path that must win over motion — a new DOWN
 * (touch interrupt), a programmatic [scrollTo]/smooth scroll (new candidates),
 * CANCEL, and detach (destruction). A tap that never passed touch slop never
 * flings, so stopping a fling can never turn into a selection. */
internal class ImeFractionalScrollView(context: Context) : HorizontalScrollView(context) {
    init {
        // HorizontalScrollView scrollX is a physical offset. Forcing LTR keeps
        // the range 0..max in RTL locales instead of a mirrored negative range.
        layoutDirection = View.LAYOUT_DIRECTION_LTR
    }

    private val motion = ImeFractionalMotion()
    private var lastRaw = 0f
    private var dispatched = 0f

    private val scroller = OverScroller(context)
    private val flingHandler = Handler(Looper.getMainLooper())
    private var flingToken = 0
    private val flingStep = object : Runnable {
        override fun run() {
            val token = flingToken
            if (token != stepToken || scroller.isFinished) return
            if (scroller.computeScrollOffset()) {
                val range = scrollRange()
                // Explicit super call: our scrollTo() override stops flings.
                superScrollTo(scroller.currX.coerceIn(range), 0)
                if (flingToken == token && !scroller.isFinished) {
                    flingHandler.postDelayed(this, FRAME_MS)
                }
            }
        }
    }
    private var stepToken = 0

    private var tracker: VelocityTracker? = null
    private var downX = 0f
    private var travelled = 0f
    // A DOWN that lands mid-fling is a brake tap, not a candidate tap: it
    // stops the fling but must not reach any child as a press, so it can
    // neither select nor long-press on release. The gesture itself stays
    // alive (the finger may still drag) and the next ordinary tap is
    // untouched.
    private var brakeGesture = false
    private var brakeDispatched = false
    private var brakePointerId = -1

    internal val flinging: Boolean get() = !scroller.isFinished && stepToken == flingToken

    private fun scrollRange(): IntRange {
        val child = getChildAt(0)
        val childWidth = child?.width ?: 0
        val viewport = width - paddingLeft - paddingRight
        return ImeCandidateFling.scrollRange(childWidth, viewport.coerceAtLeast(0), 0)
    }

    private fun superScrollTo(x: Int, y: Int) {
        super.scrollTo(x, y)
    }

    /** Stop any running fling at the current offset. Safe to call repeatedly. */
    fun stopFling() {
        flingToken++
        stepToken = flingToken
        if (!scroller.isFinished) scroller.abortAnimation()
        flingHandler.removeCallbacks(flingStep)
    }

    override fun fling(velocityX: Int) {
        val config = ViewConfiguration.get(context)
        val velocity = ImeCandidateFling.clampVelocity(
            velocityX,
            config.scaledMinimumFlingVelocity,
            config.scaledMaximumFlingVelocity,
        )
        if (velocity == 0) return
        val range = scrollRange()
        if (range.last == 0) return
        stopFling()
        val token = flingToken
        stepToken = token
        // Platform contract: fling(+v) shifts content left / scrolls rightward
        // offsets down, so the scroller velocity is the negation.
        scroller.fling(scrollX, 0, -velocity, 0, range.first, range.last, 0, 0)
        if (!scroller.isFinished) scheduleFlingStep()
    }

    private fun scheduleFlingStep() {
        flingHandler.postDelayed(flingStep, FRAME_MS)
    }

    override fun scrollTo(x: Int, y: Int) {
        // New candidates / reset land here (renderFrame, pagination source
        // change): motion must not carry into the new row.
        stopFling()
        super.scrollTo(x, y)
    }

    // smoothScrollBy/To are final in HorizontalScrollView and unused on this
    // strip; a programmatic scrollTo (the only reset path) stops the fling.

    override fun onDetachedFromWindow() {
        stopFling()
        recycleTracker()
        brakeGesture = false; brakeDispatched = false; brakePointerId = -1
        super.onDetachedFromWindow()
    }

    override fun onSizeChanged(w: Int, h: Int, oldw: Int, oldh: Int) {
        super.onSizeChanged(w, h, oldw, oldh)
        if (w != oldw) {
            stopFling()
            val range = scrollRange()
            if (scrollX !in range) superScrollTo(scrollX.coerceIn(range), scrollY)
        }
    }

    private fun recycleTracker() {
        tracker?.recycle()
        tracker = null
        travelled = 0f
    }

    override fun dispatchTouchEvent(event: MotionEvent): Boolean {
        val action = event.actionMasked
        if (action == MotionEvent.ACTION_DOWN || event.pointerCount != 1) {
            // A fresh finger always wins over a running fling. It aborts the
            // fling, but a brake tap must not become a selection: if a fling
            // was actually running, this gesture starts in brake mode.
            val wasFlinging = flinging
            stopFling()
            if (action == MotionEvent.ACTION_DOWN && event.pointerCount == 1) {
                brakeGesture = wasFlinging
                brakeDispatched = false
                brakePointerId = if (wasFlinging) event.getPointerId(0) else -1
                recycleTracker()
                tracker = VelocityTracker.obtain().also { it.addMovement(event) }
                downX = event.x
                travelled = 0f
            }
        } else if (action == MotionEvent.ACTION_MOVE) {
            tracker?.addMovement(event)
            travelled = maxOf(travelled, abs(event.x - downX))
        }
        if (action == MotionEvent.ACTION_DOWN || event.pointerCount != 1) {
            motion.reset(); lastRaw = event.x; dispatched = event.x
        } else {
            dispatched += motion.consume(event.x-lastRaw)
            lastRaw = event.x
        }
        if (brakeGesture && !brakeDispatched) {
            // The brake gesture never reaches a child as a press. It is
            // still offered to the platform so horizontal drags intercept
            // normally; a tap/long-press cannot fire from it.
            if (action == MotionEvent.ACTION_DOWN) {
                // Synthesize a cancel aimed at the press target so any
                // pending click/long-press is dropped before it can fire.
                sendBrakeCancel(event)
                brakeDispatched = true
            } else if (action == MotionEvent.ACTION_CANCEL || action == MotionEvent.ACTION_UP) {
                brakeGesture = false; brakePointerId = -1
            }
            return true
        }
        val adjusted = MotionEvent.obtain(event)
        adjusted.offsetLocation(dispatched-event.x,0f)
        val handled = try { super.dispatchTouchEvent(adjusted) } finally {
            adjusted.recycle()
            if(action == MotionEvent.ACTION_CANCEL || action == MotionEvent.ACTION_UP) motion.reset()
        }
        when (action) {
            MotionEvent.ACTION_UP -> {
                val velocityTracker = tracker
                val slop = ViewConfiguration.get(context).scaledTouchSlop
                if (velocityTracker != null && travelled > slop) {
                    velocityTracker.computeCurrentVelocity(1000)
                    val vx = velocityTracker.xVelocity
                    if (vx.isFinite() && vx != 0f) fling(vx.roundToInt())
                }
                recycleTracker()
                brakeGesture = false; brakeDispatched = false; brakePointerId = -1
            }
            MotionEvent.ACTION_CANCEL -> {
                recycleTracker()
                brakeGesture = false; brakeDispatched = false; brakePointerId = -1
            }
        }
        return handled
    }

    /** Drop any press the platform may have started for a brake tap before
     *  it can turn into a click or long-press, without consuming the
     *  gesture: a following drag still intercepts and scrolls. */
    private fun sendBrakeCancel(down: MotionEvent) {
        val cancel = MotionEvent.obtain(
            down.downTime, down.eventTime, MotionEvent.ACTION_CANCEL,
            down.x, down.y, 0,
        )
        try {
            // Establish the platform gesture with the real DOWN first. The
            // following CANCEL prevents a brake tap from selecting or
            // long-pressing, while later MOVE events still reach native
            // interception and can begin an immediate drag.
            super.dispatchTouchEvent(down)
            super.dispatchTouchEvent(cancel)
        } finally {
            cancel.recycle()
        }
    }

    private companion object {
        const val FRAME_MS = 16L
    }
}
