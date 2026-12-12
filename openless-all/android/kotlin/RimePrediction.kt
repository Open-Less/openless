package com.openless.app

internal object RimePrediction {
    private const val CONTEXT_LENGTH = 8

    fun append(context: String, committed: String): String {
        val text = context + committed
        val count = text.codePointCount(0, text.length)
        return text.substring(text.offsetByCodePoints(0, (count - CONTEXT_LENGTH).coerceAtLeast(0)))
    }

    fun rank(rows: List<String>, context: String): List<String> = rank(rows, context) { it }

    fun <T> rank(rows: List<T>, context: String, label: (T) -> String): List<T> {
        if (rows.size < 3 || context.isEmpty()) return rows
        val predictions = runCatching {
            val values = OpenLessRime.request("predict", "", context).getJSONArray("candidates")
            (0 until values.length()).associate { values.getString(it) to it }
        }.getOrDefault(emptyMap())
        return if (predictions.isEmpty()) rows else rows.take(1) + rows.drop(1).sortedBy { predictions[label(it)] ?: Int.MAX_VALUE }
    }

    fun promote(rows: List<String>, predictions: Map<String, Int>): List<String> {
        if (predictions.isEmpty()) return rows
        return rows.take(1) + rows.drop(1).sortedBy { predictions[it] ?: Int.MAX_VALUE }
    }
}
