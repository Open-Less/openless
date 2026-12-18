package com.openless.app

import ai.onnxruntime.OnnxTensor
import ai.onnxruntime.OrtEnvironment
import ai.onnxruntime.OrtSession
import android.content.Context
import java.io.File
import java.nio.FloatBuffer
import kotlin.math.exp
import kotlin.math.hypot
import kotlin.math.round

internal object ImeStrokeEncoder {
    // Allocate two endpoints per stroke, distributing remaining samples by arc length.
    fun encode(ink: InkStrokes): FloatArray? {
        if (ink.size !in 1..40 || ink.any { it.isEmpty() }) return null
        val points = ink.flatten()
        val span = maxOf(points.maxOf { it.first } - points.minOf { it.first },
            points.maxOf { it.second } - points.minOf { it.second }).toDouble()
        if (!span.isFinite() || span <= 0) return null
        val arcs = ink.map { line ->
            val arc = DoubleArray(line.size)
            for (i in 1 until line.size) {
                arc[i] = arc[i-1] + hypot(line[i].first.toDouble() - line[i-1].first,
                    line[i].second.toDouble() - line[i-1].second)
            }
            arc
        }
        val total = arcs.sumOf { it.last() }
        if (total <= 0 || !total.isFinite()) return null
        val out = FloatArray(96 * 4)
        var cumulative = 0.0
        var start = 0
        var x = points.first().first.toDouble()
        var y = points.first().second.toDouble()
        ink.forEachIndexed { s, line ->
            val arc = arcs[s]
            cumulative += arc.last()
            val end = 2 * (s+1) + round(cumulative / total * (96 - 2 * ink.size)).toInt()
            var j = 0
            for (i in start until end) {
                val target = arc.last() * (i-start) / (end-start-1)
                while (j < arc.lastIndex && arc[j+1] <= target) j++
                val k = minOf(j+1, arc.lastIndex)
                val t = if (j == k) 0.0 else (target-arc[j]) / (arc[k]-arc[j])
                val nx = line[j].first * (1-t) + line[k].first * t
                val ny = line[j].second * (1-t) + line[k].second * t
                // Include the displacement between strokes, marked by the pen-up channel.
                out[i*4] = ((nx-x)/span).toFloat()
                out[i*4+1] = ((ny-y)/span).toFloat()
                out[i*4+if (i == start) 3 else 2] = 1f
                x = nx
                y = ny
            }
            start = end
        }
        return out
    }
}

// Only the Chinese handwriting reader uses this model. Priors are ln(1 + count) / 16.
internal class ChineseInkRanking(labels: List<String>, priors: Map<String, Float>) {
    private val han = labels.indices.filter { Character.isIdeographic(labels[it].codePointAt(0)) }.toIntArray()
    private val dashes = labels.indices.filter { labels[it] in setOf("-", "_", "—", "－", "＿") }.toIntArray()
    private val boosts = FloatArray(labels.size) { i ->
        val prior = priors[labels[i]] ?: 0f
        if (prior >= .4f) (.8f * prior).coerceAtMost(.8f) else 0f
    }

    fun adjust(logits: FloatArray) {
        var bestHan = Float.NEGATIVE_INFINITY
        for (i in han) {
            bestHan = maxOf(bestHan, logits[i])
            logits[i] += boosts[i]
        }
        for (i in dashes) if (logits[i] - bestHan <= 1f) logits[i] -= .6f
    }
}

internal class ImeStrokeModel private constructor(
    private val env: OrtEnvironment, private val session: OrtSession, private val labels: List<String>,
    private val ranking: ChineseInkRanking
) {
    fun predict(ink: InkStrokes): List<ImeHandwritingRecognizer.Candidate>? {
        val features = ImeStrokeEncoder.encode(ink) ?: return null
        val logits = OnnxTensor.createTensor(env, FloatBuffer.wrap(features), longArrayOf(1,96,4)).use { input ->
            session.run(mapOf("stroke" to input)).use { result ->
                (result[0].value as Array<*>).single() as FloatArray
            }
        }
        if (logits.size != labels.size || logits.any { !it.isFinite() }) return null
        ranking.adjust(logits)
        val peak = logits.max().toDouble()
        val sum = logits.sumOf { exp(it-peak) }
        // Only rank the eight displayed candidates. Avoid boxing all 9,700 scores.
        val best = IntArray(8) { -1 }
        for (i in logits.indices) {
            var slot = best.lastIndex
            if (best[slot] >= 0 && logits[i] <= logits[best[slot]]) continue
            while (slot > 0 && (best[slot-1] < 0 || logits[i] > logits[best[slot-1]])) {
                best[slot] = best[slot-1]
                slot--
            }
            best[slot] = i
        }
        return best.map {
            ImeHandwritingRecognizer.Candidate(labels[it], (exp(logits[it]-peak)/sum).toFloat())
        }
    }

    companion object {
        private const val MODEL = "stroke_v3.int8.onnx"
        fun load(context: Context, priors: Map<String, Float>): ImeStrokeModel? {
            val local = File(context.filesDir, "models")
            val sources = listOf<(String) -> java.io.InputStream>(
                { File(local, "handwriting/$it").inputStream() }, { File(local, it).inputStream() },
                { context.assets.open("handwriting/$it") }, { context.assets.open("models/handwriting/$it") },
                { context.assets.open("models/$it") }, { context.assets.open(it) }
            )
            for (open in sources) try {
                val labels = open("labels.txt").bufferedReader().use { it.readLines() }
                if (labels.size != 9700 || labels.any { it.isEmpty() }) continue
                val bytes = open(MODEL).use { it.readBytes() }
                val env = OrtEnvironment.getEnvironment()
                val session = OrtSession.SessionOptions().use {
                    it.setIntraOpNumThreads(1)
                    env.createSession(bytes, it)
                }
                return ImeStrokeModel(env, session, labels, ChineseInkRanking(labels, priors))
            } catch (_: Exception) {
                // Try the next complete pair. Never mix local and packaged labels.
            }
            return null
        }
    }
}
