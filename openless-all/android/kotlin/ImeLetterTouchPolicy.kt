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
        val variants=when(letter.lowercase()) {
            "a" -> listOf("á","à","ä","â","æ"); "e" -> listOf("é","è","ë","ê")
            "i" -> listOf("í","ì","ï","î"); "o" -> listOf("ó","ò","ö","ô","œ")
            "u" -> listOf("ú","ù","ü","û"); "n" -> listOf("ñ"); "c" -> listOf("ç"); "s" -> listOf("ß")
            else -> emptyList()
        }
        return (listOfNotNull(secondary)+listOf(letter.lowercase(),letter.uppercase())+variants).distinct()
    }
    fun selection(x:Float, left:Float, cell:Float, count:Int):Int = ((x-left)/cell.coerceAtLeast(1f)).toInt().coerceIn(0,(count-1).coerceAtLeast(0))
}
