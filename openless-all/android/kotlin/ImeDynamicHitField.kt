package com.openless.app

import kotlin.math.abs
import kotlin.math.ln
import kotlin.math.max
import kotlin.math.min

/** Immutable bounded power field. No text, raw trace, or personal history is retained. */
internal class ImeDynamicHitField(
    val layoutRevision: Long,
    val compositionRevision: Long,
    cells: List<Cell>,
    probabilities: Map<String, Float> = emptyMap(),
    priorLayoutRevision: Long = layoutRevision,
    priorCompositionRevision: Long = compositionRevision,
) {
    enum class Mode { OFF, SHADOW, GAP_ONLY, BOUNDED;
        companion object { fun parse(value: String?) = entries.firstOrNull { it.name == value } ?: SHADOW }
    }
    data class Box(val left: Float, val top: Float, val right: Float, val bottom: Float) {
        val width get() = right-left; val height get() = bottom-top
        val cx get() = (left+right)/2; val cy get() = (top+bottom)/2
        fun contains(x: Float,y: Float) = x >= left && x < right && y >= top && y < bottom
        fun core() = Box(cx-width*.3f, cy-height*.3f, cx+width*.3f, cy+height*.3f)
    }
    data class Cell(val id: String, val visual: Box, val base: Box, val letter: Boolean, val cluster: Int = 0)
    data class Hit(val raw: String?, val resolved: String?, val proposed: String?)
    private companion object { const val MAX_SHIFT = .035f }
    private val cells = cells.toList()
    private val weights: Map<String, Float>
    val priorValid: Boolean
    init {
        val valid = priorLayoutRevision == layoutRevision && priorCompositionRevision == compositionRevision &&
            probabilities.isNotEmpty() && probabilities.values.all { it.isFinite() && it >= 0f }
        val letters = if (valid) this.cells.filter { it.letter } else emptyList()
        val logs = letters.associate { it.id to ln(max(probabilities[it.id] ?: 0f, .0001f)) }
        priorValid = valid && logs.values.distinct().size > 1
        val mean = logs.values.average().toFloat().takeIf { it.isFinite() } ?: 0f
        val proposed = letters.associate { it.id to ((logs[it.id]!!-mean).coerceIn(-2f,2f) * it.visual.width * it.visual.width * .08f) }
        var scale = 1f
        for (a in letters) for (b in letters) if (a.id < b.id && neighbours(a,b)) {
            val d = distance(a,b)
            val delta = min(a.visual.width,b.visual.width)*MAX_SHIFT
            val diff = abs(proposed[a.id]!!-proposed[b.id]!!)
            if (diff > 0f) scale = min(scale, 2f*d*delta/diff)
        }
        weights = proposed.mapValues { it.value*scale }
    }
    private fun distance(a: Cell,b: Cell): Float = kotlin.math.sqrt(
        (a.visual.cx-b.visual.cx)*(a.visual.cx-b.visual.cx)+(a.visual.cy-b.visual.cy)*(a.visual.cy-b.visual.cy))
    private fun neighbours(a: Cell,b: Cell) = a.cluster == b.cluster &&
        distance(a,b) <= max(a.visual.width,b.visual.width)*1.65f &&
        abs(a.visual.cy-b.visual.cy) <= max(a.visual.height,b.visual.height)*1.6f
    /** Static MOVE lookup returns the retained id, without allocating a Hit or core box. */
    fun staticHit(x: Float,y: Float): String? {
        var index=0
        while (index < cells.size) {
            val cell=cells[index++]
            if (cell.base.contains(x,y)) return cell.id
        }
        return null
    }
    fun hit(x: Float,y: Float,mode: Mode, exact: Boolean = false): Hit {
        val raw = cells.firstOrNull { it.base.contains(x,y) } ?: return Hit(null,null,null)
        if (exact || !raw.letter || mode == Mode.OFF || !priorValid) return Hit(raw.id,raw.id,raw.id)
        // Functional cells and ALL protected cores precede every weighted score.
        cells.firstOrNull { !it.letter && it.base.contains(x,y) }?.let { return Hit(raw.id,it.id,it.id) }
        cells.firstOrNull { it.letter && it.visual.core().contains(x,y) }?.let { return Hit(raw.id,it.id,it.id) }
        var best = raw; var bestScore = score(raw,x,y)
        for (cell in cells) {
            if (!cell.letter || !neighbours(raw,cell)) continue
            val envelope = min(cell.visual.width,raw.visual.width)*MAX_SHIFT
            val b = cell.base
            if (x < b.left-envelope || x >= b.right+envelope || y < b.top-envelope || y >= b.bottom+envelope) continue
            val next = score(cell,x,y)
            if (next < bestScore || (next == bestScore && best.id != raw.id && cell.id < best.id)) { best = cell; bestScore = next }
        }
        val resolved = when (mode) {
            Mode.SHADOW -> raw.id
            Mode.GAP_ONLY -> if (cells.any { it.visual.contains(x,y) }) raw.id else best.id
            Mode.BOUNDED -> best.id
            Mode.OFF -> raw.id
        }
        return Hit(raw.id,resolved,best.id)
    }
    private fun score(cell: Cell,x: Float,y: Float) =
        (x-cell.visual.cx)*(x-cell.visual.cx)+(y-cell.visual.cy)*(y-cell.visual.cy)-(weights[cell.id] ?: 0f)
}
