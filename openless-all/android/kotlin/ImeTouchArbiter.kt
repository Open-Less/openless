package com.openless.app

import kotlin.math.abs

/** Pure, replayable owner of ALL key semantics. Timers have no independent commit authority. */
internal class ImeTouchArbiter(private val autoAckRepeat: Boolean = true, private val emit: (Effect) -> Unit) {
    enum class State { PRESSED, SWIPE, POPUP, CURSOR, DELETE_PREVIEW, DELETE_APPROACH, DELETE_CLEAR, REPEAT, VOICE, SUPPRESSED }
    enum class ClearHit { OUTSIDE, BELOW, INSIDE }
    enum class Kind { TEXT, SPACE, DELETE, FUNCTION }
    data class Behavior(val kind: Kind, val secondary: Boolean = false, val popup: Boolean = false,
        val cursor: Boolean = false, val voice: Boolean = false, val cancelOnKeyExit: Boolean = false,
        /** Popup keys that tolerate drift before the hold fires (merged language key only). */
        val lenientHold: Boolean = false)
    data class Policy(val slop: Float, val swipe: Float, val cursorEnter: Float, val deleteEnter: Float,
        val clearEnter: Float, val step: Float, val holdMs: Long, val repeatMs: Long, val swipeDelay: Long = 0)
    enum class Action { PRESS, RELEASE, TAP, SECONDARY, POPUP, CHOICE, CURSOR, DELETE_PREVIEW, DELETE_FINISH,
        DELETE_CANCEL, DELETE_ONE, CLEAR_PREVIEW, CLEAR, VOICE_START, VOICE_END, FEEDBACK }
    data class Effect(val pointer: Int, val token: Long, val action: Action, val value: Int = 0)
    class Session(val pointer: Int, val token: Long, val behavior: Behavior, val policy: Policy,
        val x: Float, val y: Float, val downAt: Long) {
        var state = State.PRESSED; internal set
        var deadline = downAt + policy.holdMs; internal set
        var lastX = x; internal set
        var lastY = y; internal set
        var remainder = 0f; internal set
        var swipeActive = false; internal set
        var choice = 0; internal set
        var steps = 0; internal set
        internal var deleteRecalled = false
        var multi = false; internal set
        internal var exceededHoldBudget = false
        internal var repeatPending = false
        internal var repeatOrdinal = 0
        internal val feedback = hashSetOf<String>()
    }
    private val sessions = linkedMapOf<Int, Session>()
    private var serial = 0L
    private var multiCycle = false
    val active: Boolean get() = sessions.isNotEmpty()
    fun session(pointer: Int) = sessions[pointer]
    private fun effect(s: Session, action: Action, value: Int = 0) = emit(Effect(s.pointer, s.token, action, value))
    private fun feedback(s: Session, event: String) { if (s.feedback.add(event)) effect(s, Action.FEEDBACK) }
    fun down(pointer: Int, behavior: Behavior, policy: Policy, x: Float, y: Float, at: Long, hit: Boolean = true, physicalMulti: Boolean = false) {
        if (sessions.containsKey(pointer)) return
        val exclusive = sessions.values.any { it.state !in setOf(State.PRESSED, State.SUPPRESSED) }
        if (sessions.isNotEmpty() || physicalMulti) {
            multiCycle = true
            sessions.values.forEach { it.multi = true }
        }
        val s = Session(pointer, ++serial, behavior, policy, x, y, at)
        s.multi = multiCycle
        if (exclusive || !hit) s.state = State.SUPPRESSED
        sessions[pointer] = s
        if (s.state != State.SUPPRESSED) { effect(s, Action.PRESS); feedback(s, "down") }
    }
    fun move(pointer: Int, x: Float, y: Float, at: Long, inside: Boolean = true, choice: Int = 0,
        sameKey: Boolean = true, clearHit: ClearHit = ClearHit.OUTSIDE) {
        val s = sessions[pointer] ?: return
        if (s.state == State.SUPPRESSED) return
        if (s.behavior.cancelOnKeyExit && !sameKey) { suppress(s); return }
        val dx = x - s.x; val dy = y - s.y; val p = s.policy
        // A small upward roll on release is common when tapping delete repeatedly.
        val upSlop = if (s.behavior.kind == Kind.DELETE) p.slop * 1.5f else p.slop
        if (!s.behavior.lenientHold && (abs(dx) > p.slop || dy > p.slop || -dy > upSlop)) s.exceededHoldBudget = true
        if (!inside && s.state != State.POPUP && s.state != State.VOICE) { suppress(s); return }
        when (s.state) {
            State.DELETE_CLEAR -> if (s.multi || clearHit != ClearHit.INSIDE) { suppress(s); return }
            State.PRESSED -> if (!s.multi) {
                when {
                    s.behavior.kind == Kind.DELETE && -dx >= p.deleteEnter && -dx > abs(dy) * 1.3f -> {
                        s.state = State.DELETE_PREVIEW; feedback(s, "delete")
                    }
                    s.behavior.kind == Kind.DELETE && -dy > upSlop -> { suppress(s); return }
                    s.behavior.cursor && abs(dx) > p.cursorEnter && abs(dx) > abs(dy) * 1.2f -> {
                        s.state = State.CURSOR; s.lastX = x; feedback(s, "cursor")
                    }
                    s.behavior.secondary && at - s.downAt >= p.swipeDelay &&
                        -dy > p.swipe * (if (s.behavior.kind == Kind.TEXT && at - s.downAt < 35) 1.18f else 1f) &&
                        -dy > abs(dx) * (if (s.behavior.kind == Kind.TEXT) 1.4f else .75f) -> {
                        s.state = State.SWIPE; s.swipeActive = true; feedback(s, "swipe")
                    }
                }
            }
            State.SWIPE -> { s.swipeActive = -dy >= p.swipe * .55f }
            State.POPUP -> if (choice != s.choice) { s.choice = choice; effect(s, Action.CHOICE, choice); feedback(s, "choice:$choice") }
            State.CURSOR -> {
                s.remainder += x - s.lastX
                val step = p.step.coerceAtLeast(1f)
                val steps = (s.remainder/step).toInt()
                if (steps != 0) { s.remainder -= steps*step; effect(s, Action.CURSOR, steps) }
            }
            // Only a fired hold can approach the visible target. Stop repeats while
            // crossing the gap; once outside, no later sample can re-arm this press.
            State.REPEAT, State.DELETE_APPROACH -> when {
                s.multi -> { suppress(s); return }
                s.state == State.REPEAT && abs(dx) <= p.slop && abs(dy) <= p.slop -> Unit
                dy >= 0f || clearHit == ClearHit.OUTSIDE -> { suppress(s); return }
                clearHit == ClearHit.INSIDE -> {
                    s.state = State.DELETE_CLEAR; effect(s, Action.CLEAR_PREVIEW); feedback(s, "clear")
                }
                // BELOW already checks horizontal bounds; the hint can be offset at the edge.
                else -> s.state = State.DELETE_APPROACH
            }
            State.VOICE -> effect(s, Action.CHOICE, if (-dy > p.clearEnter) 1 else 0)
            else -> Unit
        }
        if (s.state == State.DELETE_PREVIEW) {
            val recalled = dy > p.clearEnter
            val steps = if (recalled || -dx < p.deleteEnter) 0 else
                (1 + ((-dx - p.deleteEnter) / p.step.coerceAtLeast(1f)).toInt()).coerceAtMost(128)
            if(recalled && !s.deleteRecalled) effect(s, Action.DELETE_CANCEL)
            else if(steps != s.steps) effect(s, Action.DELETE_PREVIEW, steps)
            s.steps = steps; s.deleteRecalled = recalled
        }
        s.lastX = x; s.lastY = y
    }
    /** Deadline is strictly after an equal-timestamp UP/MOVE. At most one repeat per pulse. */
    fun tick(at: Long) {
        sessions.values.toList().forEach { s ->
            if (sessions[s.pointer]?.token != s.token) return@forEach
            if (s.multi && s.state == State.PRESSED) return@forEach
            if (at <= s.deadline) return@forEach
            if (s.state == State.REPEAT) {
                emitRepeat(s); s.deadline = at + s.policy.repeatMs
            } else if (s.state == State.PRESSED && (!s.exceededHoldBudget || s.behavior.lenientHold)) {
                when {
                    s.behavior.kind == Kind.DELETE -> { s.state = State.REPEAT; emitRepeat(s) }
                    s.behavior.voice -> { s.state = State.VOICE; effect(s, Action.VOICE_START) }
                    s.behavior.popup -> { s.state = State.POPUP; effect(s, Action.POPUP); feedback(s, "popup") }
                }
                s.deadline = at + s.policy.repeatMs
            }
        }
    }
    private fun emitRepeat(s: Session) {
        if(s.repeatPending) return
        s.repeatPending=true;s.repeatOrdinal++;effect(s,Action.DELETE_ONE,s.repeatOrdinal)
        if(autoAckRepeat) s.repeatPending=false
    }
    fun acknowledgeRepeat(pointer: Int,token: Long,ordinal: Int) {
        sessions[pointer]?.takeIf { it.token==token && it.repeatOrdinal==ordinal }?.repeatPending=false
    }
    fun up(pointer: Int, validRelease: Boolean = true, clearHit: ClearHit = ClearHit.OUTSIDE) {
        val s = sessions.remove(pointer) ?: return
        if (sessions.isEmpty()) multiCycle = false
        // Remove BEFORE callbacks: page changes and cancellation cannot re-enter this terminal action.
        when (s.state) {
            State.PRESSED -> if (validRelease) effect(s, Action.TAP)
            State.SWIPE -> if (validRelease && s.swipeActive) effect(s, Action.SECONDARY)
            State.POPUP -> if (s.choice >= 0) effect(s, Action.CHOICE, s.choice + 1_000)
            State.DELETE_PREVIEW -> if(!validRelease || s.deleteRecalled) effect(s, Action.DELETE_CANCEL) else effect(s, Action.DELETE_FINISH, s.steps)
            State.DELETE_CLEAR -> if (validRelease && !s.multi && clearHit == ClearHit.INSIDE) effect(s, Action.CLEAR)
            State.VOICE -> effect(s, Action.VOICE_END)
            else -> Unit
        }
        effect(s, Action.RELEASE)
    }
    private fun suppress(s: Session) {
        val previous = s.state
        s.state = State.SUPPRESSED
        if (previous == State.DELETE_PREVIEW) effect(s, Action.DELETE_CANCEL)
        if (previous == State.VOICE) effect(s, Action.VOICE_END, 1)
        effect(s, Action.RELEASE)
    }
    /** A stroke that started elsewhere owns the surface: stop every live cursor drag
     *  without finishing it as a tap or deleting. */
    fun suspendCursor() {
        sessions.values.toList().forEach { s ->
            if (s.state != State.CURSOR) return@forEach
            s.state = State.SUPPRESSED
            effect(s, Action.RELEASE)
        }
    }
    fun cancel() {
        val old = sessions.values.toList(); sessions.clear(); multiCycle = false
        old.forEach { suppress(it) }
    }
}

/** Also used by custom scrolling adapters: consume integers, never discard subpixel motion. */
internal class ImeFractionalMotion {
    var remainder = 0f; private set
    fun consume(delta: Float): Int {
        if (!delta.isFinite()) return 0
        remainder += delta
        val whole = remainder.toInt(); remainder -= whole
        return whole
    }
    fun reset() { remainder = 0f }
}
