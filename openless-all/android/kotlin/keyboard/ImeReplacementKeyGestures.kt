package com.openless.app

import android.content.Context
import android.os.Handler
import android.os.Looper
import android.view.MotionEvent
import android.view.View
import android.view.ViewConfiguration
import kotlin.math.abs

// Leave time for native microphone startup without recording on ordinary taps.
// Respect explicit keyboard preferences and extended system accessibility timeouts.
internal fun spaceVoiceHoldMs(prefs: android.content.SharedPreferences): Long {
    val system = ViewConfiguration.getLongPressTimeout()
    val fallback = if (system > 500) system else 250
    return prefs.getInt("ime_hold_delay", fallback).coerceIn(200, 1000).toLong()
}

/** Touch bindings for T9 and handwriting keys outside the main grid arbiter. */
internal class ImeReplacementKeyGestures(
    private val context: Context,
    private val uxPrefs: android.content.SharedPreferences,
    private val blocked: () -> Boolean,
    private val holdingVoice: () -> Boolean,
    private val beginVoiceSlide: (Float) -> Boolean,
    private val updateVoiceSlide: (Float, Float) -> Unit,
    private val finishVoiceSlide: (Boolean) -> Unit,
    private val scheduleRefresh: () -> Unit,
    private val showKeyboardModePopup: (View) -> Unit,
    private val modePopup: () -> ImeKeyboardModePopup?,
    private val onAction: (ImeKeyAction) -> Unit,
) {
    // In-flight T9/handwriting 中/英 hold/swipe gestures reset together with the panel.
    private val languageModeCancels = java.util.IdentityHashMap<View, () -> Unit>()
    private var cancelSpace: (() -> Unit)? = null
    val spaceActive get() = cancelSpace != null
    fun cancelSpaceGesture() { cancelSpace?.invoke() }
    fun cancelLanguageGestures() { languageModeCancels.values.forEach { it() } }
    private fun dpf(value: Float) = value * context.resources.displayMetrics.density

    fun bindSpace(key: View, english: Boolean, onSwipeUp: (() -> Unit)? = null) {
        key.contentDescription = if (english) "Space, hold to speak" else "空格，按住说话"
        var pointer = -1
        var attempted = false
        var speaking = false
        var swipeArmed = false
        var downX = 0f
        var downY = 0f
        val slop = ViewConfiguration.get(context).scaledTouchSlop.toFloat()
        fun qualifiesSwipe(dx: Float, dy: Float): Boolean {
            val threshold = maxOf(dpf(8f), slop * .5f)
            return dy < -threshold && -dy >= abs(dx) * .45f
        }
        val hold = Runnable {
            if (pointer >= 0 && key.isShown && key.isAttachedToWindow) {
                attempted = true
                speaking = beginVoiceSlide(key.y)
                if (speaking && pointer < 0) finishVoiceSlide(true)
            }
        }
        fun finish(cancel: Boolean) {
            if (pointer < 0) return
            pointer = -1
            key.removeCallbacks(hold)
            key.isPressed = false
            key.parent?.requestDisallowInterceptTouchEvent(false)
            cancelSpace = null
            val swipe = swipeArmed && !cancel && !attempted && !blocked()
            swipeArmed = false
            scheduleRefresh()
            if (speaking) finishVoiceSlide(cancel)
            else if (swipe && onSwipeUp != null) onSwipeUp()
            else if (!cancel && !attempted && !blocked()) key.performClick()
        }
        key.addOnAttachStateChangeListener(object : View.OnAttachStateChangeListener {
            override fun onViewAttachedToWindow(v: View) = Unit
            override fun onViewDetachedFromWindow(v: View) = finish(true)
        })
        key.setOnTouchListener { _, e ->
            when (e.actionMasked) {
                MotionEvent.ACTION_DOWN -> if (!blocked() && !holdingVoice()) {
                    cancelSpace?.invoke()
                    pointer = e.getPointerId(0)
                    attempted = false
                    speaking = false
                    swipeArmed = false
                    downX = e.x; downY = e.y
                    cancelSpace = { finish(true) }
                    key.isPressed = true
                    key.parent?.requestDisallowInterceptTouchEvent(true)
                    key.postDelayed(hold, spaceVoiceHoldMs(uxPrefs))
                }
                MotionEvent.ACTION_CANCEL, MotionEvent.ACTION_POINTER_DOWN -> finish(true)
                MotionEvent.ACTION_MOVE, MotionEvent.ACTION_UP -> if (pointer >= 0) {
                    if (e.getPointerId(0) != pointer) finish(true)
                    else {
                        if (onSwipeUp != null && !speaking && !attempted) {
                            val dx = e.x - downX
                            val dy = e.y - downY
                            if (!swipeArmed && qualifiesSwipe(dx, dy)) {
                                swipeArmed = true
                                key.removeCallbacks(hold)
                                key.isPressed = false
                            }
                        }
                        if (speaking) updateVoiceSlide(e.rawX, e.rawY)
                        else if (!swipeArmed && (e.x !in -dpf(8f)..key.width+dpf(8f) || e.y !in -dpf(8f)..key.height+dpf(8f))) finish(true)
                        if (e.actionMasked == MotionEvent.ACTION_UP) finish(false)
                    }
                }
            }
            true
        }
    }
    fun holdDelay() = uxPrefs.getInt("ime_hold_delay", ViewConfiguration.getLongPressTimeout()).coerceIn(200, 1000).toLong()

    /** Short tap toggles the language via the view's own click; hold or swipe up opens the mode popup. */
    fun bindLanguageModeKey(view: View) {
        val handler = Handler(Looper.getMainLooper())
        val slop = ViewConfiguration.get(context).scaledTouchSlop.toFloat()
        var pointer = -1
        var downX = 0f
        var downY = 0f
        var opened = false
        var moved = false
        fun qualifies(dx: Float, dy: Float): Boolean {
            val threshold = maxOf(dpf(10f), slop * .5f)
            return dy < -threshold && -dy >= abs(dx) * .45f
        }
        val holdRunnable = Runnable {
            if (pointer >= 0 && view.isAttachedToWindow && view.isShown && !blocked()) {
                opened = true
                view.isPressed = false
                showKeyboardModePopup(view)
            }
        }
        fun reset() {
            handler.removeCallbacks(holdRunnable)
            pointer = -1
            opened = false
            view.isPressed = false
            view.parent?.requestDisallowInterceptTouchEvent(false)
        }
        languageModeCancels[view] = { reset() }
        view.addOnAttachStateChangeListener(object : View.OnAttachStateChangeListener {
            override fun onViewAttachedToWindow(v: View) = Unit
            override fun onViewDetachedFromWindow(v: View) {
                reset()
                languageModeCancels.remove(v)
            }
        })
        view.setOnTouchListener { _, e ->
            when (e.actionMasked) {
                MotionEvent.ACTION_DOWN -> {
                    reset()
                    if (blocked()) return@setOnTouchListener true
                    pointer = e.getPointerId(0)
                    downX = e.x; downY = e.y
                    moved = false
                    view.isPressed = true
                    view.parent?.requestDisallowInterceptTouchEvent(true)
                    handler.postDelayed(holdRunnable, holdDelay())
                }
                MotionEvent.ACTION_MOVE -> if (pointer >= 0) {
                    if (e.getPointerId(e.actionIndex) != pointer) { reset(); return@setOnTouchListener true }
                    val dx = e.x - downX
                    val dy = e.y - downY
                    if (abs(dx) > slop || abs(dy) > slop) moved = true
                    if (!opened && qualifies(dx, dy)) {
                        opened = true
                        handler.removeCallbacks(holdRunnable)
                        view.isPressed = false
                        showKeyboardModePopup(view)
                    }
                    // The same finger keeps sliding: move the popup highlight.
                    if (opened) modePopup()?.slideHighlight(e.rawX, e.rawY)
                }
                MotionEvent.ACTION_UP -> {
                    if (pointer >= 0 && e.getPointerId(e.actionIndex) == pointer) {
                        val dx = e.x - downX
                        val dy = e.y - downY
                        val wasOpened = opened
                        val swipe = !wasOpened && qualifies(dx, dy)
                        val inside = e.x >= 0 && e.y >= 0 && e.x < view.width && e.y < view.height
                        val wasMoved = moved
                        // Release commits a slid highlight; with no movement the
                        // popup stays up for a tap (and the key never toggles).
                        val committed = if (wasOpened || swipe) {
                            modePopup()?.slideHighlight(e.rawX, e.rawY) == true &&
                                modePopup()?.commitSlideHighlight() == true
                        } else false
                        if (wasOpened || swipe) {
                            if (!committed && !wasOpened && swipe) showKeyboardModePopup(view)
                        } else if (inside && !wasMoved && !blocked()) view.performClick()
                        reset()
                    } else reset()
                }
                MotionEvent.ACTION_CANCEL, MotionEvent.ACTION_POINTER_DOWN -> reset()
                MotionEvent.ACTION_POINTER_UP -> if (pointer >= 0 && e.getPointerId(e.actionIndex) == pointer) reset()
            }
            true
        }
    }

    /** T9 digit key: tap = pinyin digit, hold/swipe up = literal digit with a generous up-swipe corridor. */
    fun bindT9KeyGesture(view: View, spec: ImeKeySpec) {
        val digit = spec.secondary?.takeIf { it.length == 1 && it[0].isDigit() } ?: return
        val handler = Handler(Looper.getMainLooper())
        val slop = ViewConfiguration.get(context).scaledTouchSlop.toFloat()
        var pointer = -1
        var downX = 0f
        var downY = 0f
        var moved = false
        var swiped = false
        var held = false
        fun threshold(): Float = maxOf(dpf(8f), slop * .5f)
        fun qualifies(dx: Float, dy: Float): Boolean = dy < -threshold() && -dy >= abs(dx) * .45f
        val holdRunnable = Runnable {
            if (pointer >= 0 && view.isAttachedToWindow && view.isShown && !held && !swiped) {
                held = true
                view.isPressed = false
                onAction(ImeKeyAction.Text(digit, literalDecimal = true))
            }
        }
        fun reset() {
            handler.removeCallbacks(holdRunnable)
            pointer = -1
            moved = false
            swiped = false
            held = false
            view.isPressed = false
            view.parent?.requestDisallowInterceptTouchEvent(false)
        }
        view.setOnTouchListener { _, e ->
            when (e.actionMasked) {
                MotionEvent.ACTION_DOWN -> {
                    reset()
                    if (blocked()) return@setOnTouchListener true
                    pointer = e.getPointerId(0)
                    downX = e.x; downY = e.y
                    view.isPressed = true
                    view.parent?.requestDisallowInterceptTouchEvent(true)
                    handler.postDelayed(holdRunnable, holdDelay())
                }
                MotionEvent.ACTION_MOVE -> if (pointer >= 0) {
                    if (e.getPointerId(e.actionIndex) != pointer) { reset(); return@setOnTouchListener true }
                    val dx = e.x - downX
                    val dy = e.y - downY
                    if (abs(dx) > slop || abs(dy) > slop) moved = true
                    if (!swiped && !held && qualifies(dx, dy)) {
                        swiped = true
                        handler.removeCallbacks(holdRunnable)
                        view.isPressed = false
                    }
                }
                MotionEvent.ACTION_UP -> {
                    if (pointer >= 0 && e.getPointerId(e.actionIndex) == pointer) {
                        val dx = e.x - downX
                        val dy = e.y - downY
                        val wasHeld = held
                        val swipe = swiped || qualifies(dx, dy)
                        val inside = e.x >= 0 && e.y >= 0 && e.x < view.width && e.y < view.height
                        reset()
                        when {
                            wasHeld -> Unit
                            swipe -> onAction(ImeKeyAction.Text(digit, literalDecimal = true))
                            inside && !moved && !blocked() -> view.performClick()
                            else -> Unit
                        }
                    } else reset()
                }
                MotionEvent.ACTION_CANCEL, MotionEvent.ACTION_POINTER_DOWN -> reset()
                MotionEvent.ACTION_POINTER_UP -> if (pointer >= 0 && e.getPointerId(e.actionIndex) == pointer) reset()
            }
            true
        }
    }
}
