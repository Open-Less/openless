package com.openless.app

import android.content.Context
import org.json.JSONArray
import java.io.InputStream
import java.util.zip.GZIPInputStream
import kotlin.math.hypot

/** Offline pen-order matcher. No network, editor text, Android OCR or GMS dependency.
 * Templates and ink share aspect-preserving normalization and arc-length resampling.
 * This is single-character recognition, not cursive/multi-character handwriting.
 */
internal class ImeHandwritingRecognizer(input: InputStream) {
    data class Candidate(val text: String, val confidence: Float)
    private data class Template(val text: String, val points: FloatArray)
    private val templates: Map<Int, List<Template>>
    init {
        val groups = mutableMapOf<Int, MutableList<Template>>()
        GZIPInputStream(input).bufferedReader().useLines { lines ->
            lines.drop(1).forEach { line ->
                val row = JSONArray(line); val strokes = row.getJSONArray(1)
                val ink = (0 until strokes.length()).map { s ->
                    val stroke = strokes.getJSONArray(s)
                    (0 until stroke.length()).map { p ->
                        val point = stroke.getJSONArray(p)
                        point.getDouble(0).toFloat() / 1024f to (900f - point.getDouble(1).toFloat()) / 1024f
                    }
                }
                normalize(ink)?.let { groups.getOrPut(ink.size) { mutableListOf() }.add(Template(row.getString(0), it)) }
            }
        }
        templates = groups
        check(templates.values.sumOf { it.size } > 9000) { "手写字库不完整，请重新安装应用" }
    }
    fun recognize(ink: List<List<Pair<Float, Float>>>): List<Candidate> {
        if (ink.size !in 1..32 || ink.any { it.size !in 1..256 } || ink.sumOf { it.size } > 4096) return emptyList()
        if (ink.flatten().any { it.first !in 0f..1f || it.second !in 0f..1f }) return emptyList()
        val points = normalize(ink) ?: return emptyList()
        return templates[ink.size].orEmpty().asSequence().map { template ->
            var distance = 0f
            for (i in points.indices) { val d = points[i] - template.points[i]; distance += d * d }
            template.text to distance / points.size
        }.filter { it.second < .12f }.sortedBy { it.second }.take(8)
            .map { Candidate(it.first, (1f - it.second * 5f).coerceIn(0f, 1f)) }.toList()
    }
    private fun normalize(ink: List<List<Pair<Float, Float>>>): FloatArray? {
        if (ink.isEmpty() || ink.any { it.isEmpty() }) return null
        val all = ink.flatten()
        if (all.any { !it.first.isFinite() || !it.second.isFinite() }) return null
        val minX = all.minOf { it.first }; val minY = all.minOf { it.second }
        val w = all.maxOf { it.first } - minX; val h = all.maxOf { it.second } - minY
        val scale = maxOf(w, h)
        if (scale < .015f) return null
        val output = FloatArray(ink.size * 32)
        var offset = 0
        for (stroke in ink) {
            val lengths = FloatArray(stroke.size)
            for (i in 1 until stroke.size) lengths[i] = lengths[i - 1] + hypot(stroke[i].first - stroke[i - 1].first, stroke[i].second - stroke[i - 1].second)
            val total = lengths.last(); var edge = 1
            repeat(16) { n ->
                val target = total * n / 15f
                while (edge < stroke.size && lengths[edge] < target) edge++
                val p = if (edge >= stroke.size || total < .000001f) stroke.last() else {
                    val a = stroke[edge - 1]; val b = stroke[edge]
                    val t = (target - lengths[edge - 1]) / (lengths[edge] - lengths[edge - 1]).coerceAtLeast(.000001f)
                    a.first + (b.first - a.first) * t to a.second + (b.second - a.second) * t
                }
                output[offset++] = (p.first - minX) / scale + (1f - w / scale) / 2f
                output[offset++] = (p.second - minY) / scale + (1f - h / scale) / 2f
            }
        }
        return output
    }
    companion object {
        @Volatile private var instance: ImeHandwritingRecognizer? = null
        @Synchronized fun get(context: Context): ImeHandwritingRecognizer = instance ?: ImeHandwritingRecognizer(
            context.applicationContext.assets.open("handwriting/openless-ink-templates.bin")
        ).also { instance = it }
    }
}
