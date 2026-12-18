package com.openless.app

/** A circular pool: overlapping cells keep both their View and their absolute y. */
internal data class ImeExpandedWindow(val start: Int, val end: Int, val height: Int) {
    val size get() = end - start
    fun position(slot: Int) = start + (slot - start % size + size) % size
}
