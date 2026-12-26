package com.openless.app

import android.content.Context
import org.json.JSONArray
import java.io.InputStream
import java.util.zip.GZIPInputStream
import kotlin.math.hypot

/** Offline pen-order matcher. No network, editor text, Android OCR or GMS dependency.
 * Templates and ink share aspect-preserving normalization and arc-length resampling.
 * A bounded alternate segmentation tolerates a joined pair or a stray pen lift.
 */
internal class ImeHandwritingRecognizer(input: InputStream, frequencies: InputStream? = null, context: Context? = null) {
    private val priors: Map<String, Float>
    data class Candidate(val text: String, val confidence: Float)
    private data class Shape(val points: FloatArray, val aspect: Float, val directions: FloatArray)
    private data class Template(val text: String, val shape: Shape, val prior: Float)
    private val templates: Map<Int, List<Template>>
    init {
        val groups = mutableMapOf<Int, MutableList<Template>>()
        priors = frequencies?.bufferedReader()?.useLines { lines ->
            lines.associate { line ->
                val count = line.substringAfter('\t').toFloatOrNull() ?: 0f
                line.substringBefore('\t') to (kotlin.math.ln(1f + count) / 16f).coerceIn(0f, 1f)
            }
        }.orEmpty()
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
                val text = row.getString(0)
                normalize(ink)?.let { groups.getOrPut(ink.size) { mutableListOf() }.add(Template(text, it, priors[text] ?: 0f)) }
            }
        }
        templates = groups
        check(templates.values.sumOf { it.size } > 9000) { "手写字库不完整，请重新安装应用" }
    }
    private val model by lazy { context?.let { ImeStrokeModel.load(it, priors) } }
    fun recognize(ink: List<List<Pair<Float, Float>>>): List<Candidate> {
        if (ink.size !in 1..40 || ink.any { it.size !in 1..256 } || ink.sumOf { it.size } > 4096) return emptyList()
        if (ink.flatten().any { it.first !in 0f..1f || it.second !in 0f..1f }) return emptyList()
        try {
            model?.predict(ink)?.let { return it }
        } catch (_: Exception) {
            // An incompatible model must not interrupt handwriting input.
        } catch (_: LinkageError) {
            // Native runtime unavailable for this ABI.
        }
        if (ink.size > 32) return emptyList()
        val original = normalize(ink) ?: return emptyList()
        val scores = mutableMapOf<String, Float>()
        fun match(shape: Shape, penalty: Float) {
            for (template in templates[shape.points.size / 32].orEmpty()) {
                val error = distance(shape, template.shape) + penalty
                if (error >= .12f) continue
                // A bounded prior breaks near ties, never rescues a poor shape.
                val score = error + .009f * (1f - template.prior)
                if (score < (scores[template.text] ?: Float.MAX_VALUE)) scores[template.text] = score
            }
        }
        match(original, 0f)
        fun gap(a: Pair<Float, Float>, b: Pair<Float, Float>) = hypot(a.first-b.first, a.second-b.second)
        val span = ink.flatten().let { points -> maxOf(points.maxOf { it.first } - points.minOf { it.first }, points.maxOf { it.second } - points.minOf { it.second }) }
        val lift = (1 until ink.size).minByOrNull { gap(ink[it-1].last(), ink[it].first()) }
        if (lift != null && gap(ink[lift-1].last(), ink[lift].first()) < span * .18f) {
            val merged = ink.toMutableList()
            merged[lift-1] = merged[lift-1] + merged.removeAt(lift)
            normalize(merged)?.let { match(it, .009f) }
        }
        // Rapid returns between strokes form a connector, often with a sharp turn
        // at both ends. Try only the strongest two bridges, not every partition.
        data class Bridge(val score: Float, val stroke: Int, val from: Int, val to: Int)
        val bridges = mutableListOf<Bridge>()
        ink.forEachIndexed { s, line ->
            // Ignore intermediate samples on nearly straight runs when locating
            // a connector. Keep the original samples for the actual match.
            val corners = mutableListOf<Int>()
            for (i in line.indices) {
                while (corners.size >= 2) {
                    val a = line[corners[corners.lastIndex - 1]]
                    val b = line[corners.last()]
                    if (gap(a,b) + gap(b,line[i]) - gap(a,line[i]) > .002f * span) break
                    corners.removeAt(corners.lastIndex)
                }
                corners.add(i)
            }
            for (i in 1 until corners.size - 2) {
                val a = line[corners[i]]; val b = line[corners[i+1]]
                if (gap(a,b) < .08f * span) continue
                val cost = gap(line.first(), a) + gap(b, line.last()) - gap(line.first(), b) - gap(a, line.last())
                if (cost > 0f) bridges.add(Bridge(cost, s, corners[i], corners[i+1]))
            }
        }
        for ((_, s, from, to) in bridges.sortedByDescending { it.score }.take(2)) {
            val split = ink.toMutableList()
            split[s] = ink[s].take(from+1)
            split.add(s+1, ink[s].drop(to))
            normalize(split)?.let { match(it, .009f) }
        }
        return scores.entries.sortedBy { it.value }.take(8).map {
            Candidate(it.key, (1f - it.value * 5f).coerceIn(0f, 1f))
        }
    }
    private fun distance(a: Shape, b: Shape): Float {
        var positional = 0f
        var direction = 0f
        for (i in a.points.indices) {
            val d = a.points[i] - b.points[i]
            positional += d * d * if (i % 32 < 2 || i % 32 >= 30) 2f else 1f
        }
        for (i in a.directions.indices) {
            val d = a.directions[i] - b.directions[i]
            direction += d*d
        }
        val aspect = a.aspect - b.aspect
        return positional / (a.points.size * 1.125f) + .012f * direction / a.directions.size + .025f * aspect * aspect
    }
    private fun normalize(ink: List<List<Pair<Float, Float>>>): Shape? {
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
        val directions = FloatArray(ink.size * 6)
        for (i in directions.indices step 2) {
            val start = i / 6 * 32 + (i % 6) * 5
            val dx = output[start + 10] - output[start]
            val dy = output[start + 11] - output[start + 1]
            val length = hypot(dx, dy).coerceAtLeast(.035f)
            directions[i] = dx / length
            directions[i + 1] = dy / length
        }
        return Shape(output, w / (w + h), directions)
    }
    companion object {
        @Volatile private var instance: ImeHandwritingRecognizer? = null
        @Synchronized fun get(context: Context): ImeHandwritingRecognizer = instance ?: ImeHandwritingRecognizer(
            context.applicationContext.assets.open("handwriting/openless-ink-templates.bin"),
            context.applicationContext.assets.open("stroke-frequency.tsv"), context.applicationContext
        ).also { instance = it }
    }
}
