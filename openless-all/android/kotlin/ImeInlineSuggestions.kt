package com.openless.app

import java.math.BigDecimal
import java.math.MathContext
import java.math.RoundingMode

internal data class ImeClipOffer(val timestamp: Long, val text: String) {
    // Code-point safe was not enough: a 160th cut could still split a ZWJ
    // emoji (family/skin-tone sequences) and paint garbage in the chip.
    val preview: String = ImeGraphemeText.preview(text, PREVIEW_GRAPHEMES)
    companion object {
        const val TTL = 120_000L
        private const val PREVIEW_GRAPHEMES = 160
        fun remaining(timestamp: Long, now: Long, consumed: Long): Long =
            if (timestamp > 0 && timestamp != consumed && now - timestamp in 0L until TTL)
                TTL - (now - timestamp) else 0L
    }
}

/** Parse only a bounded arithmetic suffix, never run scripts or evaluate an invalid tail. */
internal data class ImeCalculation(val expression: String, val result: String) {
    val suffix get() = "=$result"
    val equation get() = expression + suffix

    companion object {
        const val LIMIT = 96
        const val SYMBOLS = "0123456789.+-*/×÷−＋－＊／．()（）"
        fun from(before: String): ImeCalculation? {
            if (before.lastOrNull()?.let { it in '0'..'9' || it in ")）" } != true) return null
            val source = before.takeLast(LIMIT + 1).takeLastWhile { it in SYMBOLS || it == ' ' }.trimStart()
            if (source.length !in 3..LIMIT || source.none { it in "+-*/×÷−＋－＊／" }) return null
            val preceding = before.getOrNull(before.length - source.length - 1)
            if (preceding != null && (preceding in "^%_=," || preceding in 'a'..'z' || preceding in 'A'..'Z')) return null
            val normalized = source.replace('×','*').replace('÷','/').replace('−','-')
                .replace('＋','+').replace('－','-').replace('＊','*').replace('／','/').replace('．','.')
                .replace('（','(').replace('）',')')
            return try {
                ImeCalculation(source, Parser(normalized).evaluate())
            } catch (_: IllegalArgumentException) { null } catch (_: ArithmeticException) { null }
        }
    }

    private class Parser(val input: String) {
        var index = 0
        var operators = 0
        fun eat(c: Char): Boolean {
            if (c != '.') while (input.getOrNull(index) == ' ') index++
            if (input.getOrNull(index) != c) return false
            index++
            return true
        }
        fun evaluate(): String {
            val value = sum()
            require(index == input.length && operators > 0)
            val shown = value.setScale(12, RoundingMode.HALF_UP).stripTrailingZeros()
            require(value.signum() == 0 || shown.signum() != 0)
            return shown.toPlainString().also { require(it.length <= 48) }
        }
        fun sum(): BigDecimal {
            var n = product()
            while (true) {
                n = when {
                    eat('+') -> n + product()
                    eat('-') -> n - product()
                    else -> return n
                }
                operators++
            }
        }
        fun product(): BigDecimal {
            var n = atom()
            while (true) {
                n = when {
                    eat('*') -> n * atom()
                    eat('/') -> n.divide(atom(), MathContext.DECIMAL128)
                    else -> return n
                }
                operators++
            }
        }
        fun atom(): BigDecimal {
            val negative = eat('-')
            val n = if (eat('(')) sum().also { require(eat(')')) } else {
                val start = index
                while (input.getOrNull(index)?.isDigit() == true) index++
                if (eat('.')) {
                    require(input.getOrNull(index)?.isDigit() == true)
                    while (input.getOrNull(index)?.isDigit() == true) index++
                }
                require(index - start in 1..24)
                input.substring(start, index).toBigDecimal()
            }
            return if (negative) -n else n
        }
    }
}
