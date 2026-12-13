package com.openless.app

import kotlin.math.abs

internal object ImeLetterTouchPolicy {
    enum class Direction { TAP, CURSOR, SECONDARY }
    fun direction(dx: Float, dy: Float, horizontalThreshold: Float, upwardThreshold: Float): Direction = when {
        abs(dx) > horizontalThreshold && abs(dx) > abs(dy) -> Direction.CURSOR
        -dy > upwardThreshold && -dy >= abs(dx) -> Direction.SECONDARY
        else -> Direction.TAP
    }
    fun alternatives(letter: String, secondary: String?): List<String> {
        return listOfNotNull(letter.uppercase(), secondary, letter.lowercase()).distinct()
    }
    fun selection(x:Float, left:Float, cell:Float, count:Int):Int = ((x-left)/cell.coerceAtLeast(1f)).toInt().coerceIn(0,(count-1).coerceAtLeast(0))
}
