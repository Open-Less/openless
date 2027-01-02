package com.openless.app

/** Normalized five-column numeric pad. Operators divide the upper three rows into quarters. */
internal object ImeNumericGeometry {
    data class Box(val left: Float, val top: Float, val right: Float, val bottom: Float)
    fun boxes(rows: List<List<ImeKeySpec>>, width: Float, height: Float): Map<String, Box> {
        val result = linkedMapOf<String, Box>()
        fun cell(id: String, col: Int, top: Float, bottom: Float) {
            result[id] = Box(col * width / 5, top * height, (col + 1) * width / 5, bottom * height)
        }
        listOf("+", "-", "*", "/").forEachIndexed { i, s -> cell("numeric_symbol_$s", 0, i * .1875f, (i + 1) * .1875f) }
        (1..9).forEach { n -> val r = (n - 1) / 3; cell("number_$n", (n - 1) % 3 + 1, r * .25f, (r + 1) * .25f) }
        listOf("backspace", "numeric_symbol_@", "numeric_symbol_.").forEachIndexed { i, id -> cell(id, 4, i * .25f, (i + 1) * .25f) }
        rows.last().forEachIndexed { col, key -> cell(key.id, col, .75f, 1f) }
        return result
    }
}
