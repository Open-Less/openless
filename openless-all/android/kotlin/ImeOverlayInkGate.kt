package com.openless.app

import kotlin.math.abs
import kotlin.math.hypot

/**
 * Separates overlay handwriting from the ordinary letter-key gesture path.
 *
 * A stream that starts on a letter key becomes a stroke only after it clearly
 * leaves the key. Until then the key keeps ownership, so a held letter still
 * reaches its long-press/up-swipe logic and ink can never steal it. A key that
 * owns an up-swipe (a letter with a secondary character) additionally keeps any
 * steeply upward drag, because that drag *is* its swipe. The space row is never
 * eligible: it keeps cursor dragging, which the caller suspends while a stroke
 * is in flight.
 */
internal class ImeOverlayInkGate(private val activationSlop: Float) {
    var pointer = -1
        private set
    var armed = false
        private set
    var claiming = false
        private set
    /** The owning key's up-swipe claims steep upward drags instead of the stroke. */
    private var upSwipeReserved = false
    private var startX = 0f
    private var startY = 0f
    private var threshold = activationSlop

    init { require(activationSlop.isFinite() && activationSlop >= 0f) }

    fun begin(id: Int, x: Float, y: Float, eligible: Boolean, upSwipe: Boolean = false,
              slop: Float = activationSlop) {
        pointer = id
        startX = x
        startY = y
        threshold = if (slop.isFinite() && slop >= 0f) slop else activationSlop
        armed = eligible && x.isFinite() && y.isFinite()
        upSwipeReserved = armed && upSwipe
        claiming = false
    }

    /** True once the drag is decisive and must switch from the key to a stroke. */
    fun claim(x: Float, y: Float, keyOwnsStream: Boolean): Boolean {
        if (!armed || claiming || !keyOwnsStream) return false
        if (!x.isFinite() || !y.isFinite()) return false
        val dx = x - startX
        val dy = y - startY
        if (hypot(dx, dy) <= threshold) return false
        // Mirrors the arbiter's own swipe condition, so ink never converts a drag the
        // key would already have committed to its secondary character.
        if (upSwipeReserved && dy < 0f && -dy > abs(dx) * SWIPE_RISE) { armed = false; return false }
        armed = false
        claiming = true
        return true
    }

    /** The key already committed to its own gesture; never convert it to ink later. */
    fun abandon() { armed = false; upSwipeReserved = false }

    fun end() {
        pointer = -1
        armed = false
        claiming = false
        upSwipeReserved = false
    }

    companion object {
        /** Same rise-per-run ratio the arbiter uses for a letter key's up-swipe. */
        const val SWIPE_RISE = 1.4f
    }
}
