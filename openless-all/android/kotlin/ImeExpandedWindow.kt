package com.openless.app

/** A circular pool: overlapping cells keep both their View and their absolute y. */
internal data class ImeExpandedWindow(val start: Int, val end: Int, val height: Int) {
    val size get() = end - start
    fun position(slot: Int) = start + (slot - start % size + size) % size

    companion object {
        fun at(count: Int, scrollY: Int, viewport: Int, row: Int): ImeExpandedWindow {
            val rows = (count + 3) / 4
            val capacity = (viewport + row - 1) / row + 5
            val size = minOf(count, capacity * 4)
            val first = ((scrollY / row - 2) * 4).coerceIn(0, count - size)
            return ImeExpandedWindow(first, first + size, rows * row)
        }
    }
}
