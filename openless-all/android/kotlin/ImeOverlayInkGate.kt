package com.openless.app

import kotlin.math.hypot

/**
 * Separates overlay handwriting from the ordinary letter-key gesture path.
 *
 * A stream that starts on a letter key becomes a stroke only after it clearly
 * leaves the key. Until then the key keeps ownership, so a held letter still
 * reaches its long-press/up-swipe logic and ink can never steal it. The space
 * row is never eligible: it keeps cursor dragging, which the caller suspends
 * while a stroke is in flight.
 */
internal class ImeOverlayInkGate(private val activationSlop: Float) {
    var pointer = -1
        private set
    var armed = false
        private set
    var claiming = false
        private set
    private var startX = 0f
    private var startY = 0f

    init { require(activationSlop.isFinite() && activationSlop >= 0f) }

    fun begin(id: Int, x: Float, y: Float, eligible: Boolean) {
        pointer = id
        startX = x
        startY = y
        armed = eligible && x.isFinite() && y.isFinite()
        claiming = false
    }

    /** True once the drag is decisive and must switch from the key to a stroke. */
    fun claim(x: Float, y: Float, keyOwnsStream: Boolean): Boolean {
        if (!armed || claiming || !keyOwnsStream) return false
        if (!x.isFinite() || !y.isFinite()) return false
        if (hypot(x - startX, y - startY) <= activationSlop) return false
        armed = false
        claiming = true
        return true
    }

    /** The key already committed to its own gesture; never convert it to ink later. */
    fun abandon() { armed = false }

    fun end() {
        pointer = -1
        armed = false
        claiming = false
    }
}
