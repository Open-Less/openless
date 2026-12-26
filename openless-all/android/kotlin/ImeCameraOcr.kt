package com.openless.app

import android.content.Context
import android.graphics.Bitmap
import org.json.JSONArray
import org.json.JSONObject
import java.io.ByteArrayOutputStream
import java.io.File
import java.util.Locale
import kotlin.math.abs
import kotlin.math.atan2
import kotlin.math.max
import kotlin.math.min

/** One corner of an OCR text box in bitmap pixel coordinates. */
internal data class ImeOcrPoint(val x: Float, val y: Float) {
    fun clamped(width: Float, height: Float): ImeOcrPoint =
        ImeOcrPoint(x.coerceIn(0f, width), y.coerceIn(0f, height))
}

/**
 * Four-corner OCR text box (clockwise: top-left, top-right, bottom-right,
 * bottom-left). ML Kit returns tilted lines as corner points; keeping the
 * quad lets the selector draw the real polygon and hit-test it accurately
 * instead of flattening it to an axis-aligned rectangle.
 */
internal data class ImeOcrQuad(
    val topLeft: ImeOcrPoint,
    val topRight: ImeOcrPoint,
    val bottomRight: ImeOcrPoint,
    val bottomLeft: ImeOcrPoint,
) {
    val points: List<ImeOcrPoint> get() = listOf(topLeft, topRight, bottomRight, bottomLeft)

    val left: Float get() = min(min(topLeft.x, topRight.x), min(bottomRight.x, bottomLeft.x))
    val top: Float get() = min(min(topLeft.y, topRight.y), min(bottomRight.y, bottomLeft.y))
    val right: Float get() = max(max(topLeft.x, topRight.x), max(bottomRight.x, bottomLeft.x))
    val bottom: Float get() = max(max(topLeft.y, topRight.y), max(bottomRight.y, bottomLeft.y))
    val width: Float get() = (right - left).coerceAtLeast(0f)
    val height: Float get() = (bottom - top).coerceAtLeast(0f)

    fun area(): Float {
        val pts = points
        var sum = 0f
        for (index in pts.indices) {
            val a = pts[index]
            val b = pts[(index + 1) % pts.size]
            sum += a.x * b.y - b.x * a.y
        }
        return abs(sum) / 2f
    }

    fun isValid(): Boolean = points.all { it.x.isFinite() && it.y.isFinite() } && area() > 1f

    fun clamped(width: Float, height: Float): ImeOcrQuad = ImeOcrQuad(
        topLeft.clamped(width, height),
        topRight.clamped(width, height),
        bottomRight.clamped(width, height),
        bottomLeft.clamped(width, height),
    )

    companion object {
        fun fromRect(left: Float, top: Float, right: Float, bottom: Float): ImeOcrQuad =
            ImeOcrQuad(
                ImeOcrPoint(left, top),
                ImeOcrPoint(right, top),
                ImeOcrPoint(right, bottom),
                ImeOcrPoint(left, bottom),
            )

        /**
         * Orders four arbitrary points clockwise starting at the top-left-most
         * corner. Handles ML Kit corner points in any input order and rejects
         * degenerate (collinear/duplicate) quads.
         */
        fun fromPoints(points: List<ImeOcrPoint>): ImeOcrQuad? {
            if (points.size != 4) return null
            if (points.any { !it.x.isFinite() || !it.y.isFinite() }) return null
            val cx = points.sumOf { it.x.toDouble() } / 4.0
            val cy = points.sumOf { it.y.toDouble() } / 4.0
            val sorted = points.sortedBy { atan2(it.y - cy, it.x - cx) }
            val start = sorted.indices.minByOrNull { sorted[it].x + sorted[it].y } ?: 0
            val ordered = (0 until 4).map { sorted[(start + it) % 4] }
            val quad = ImeOcrQuad(ordered[0], ordered[1], ordered[2], ordered[3])
            return quad.takeIf { it.isValid() }
        }
    }
}

/**
 * One recognised text block from a captured photo.
 *
 * [left]/[top]/[right]/[bottom] are pixel bounds inside the captured bitmap and
 * only decide reading order; insertion always uses the raw [text].
 */
internal data class ImeOcrBlock(
    val text: String,
    val left: Float = 0f,
    val top: Float = 0f,
    val right: Float = 0f,
    val bottom: Float = 0f,
    /** Optional tilted 4-corner box; when present it wins over [left]..[bottom]. */
    val quad: ImeOcrQuad? = null,
) {
    private val validQuad: ImeOcrQuad? get() = quad?.takeIf { it.isValid() }
    private val hasRect: Boolean get() = right - left > .5f && bottom - top > .5f

    val effectiveLeft: Float get() = if (hasRect || validQuad == null) left else validQuad!!.left
    val effectiveTop: Float get() = if (hasRect || validQuad == null) top else validQuad!!.top
    val effectiveRight: Float get() = if (hasRect || validQuad == null) right else validQuad!!.right
    val effectiveBottom: Float get() = if (hasRect || validQuad == null) bottom else validQuad!!.bottom
    val width: Float get() = (effectiveRight - effectiveLeft).coerceAtLeast(0f)
    val height: Float get() = (effectiveBottom - effectiveTop).coerceAtLeast(0f)

    companion object {
        /** Visual reading order: line by line, left to right inside a line. */
        fun ordered(blocks: List<ImeOcrBlock>): List<ImeOcrBlock> {
            val visible = blocks.filter { it.text.isNotBlank() }
            if (visible.size < 2) return visible
            val lineHeight = visible.map { it.height }.filter { it > 0f }.sorted().let {
                if (it.isEmpty()) 0f else it[it.size / 2]
            }
            // A block joins the previous line when its vertical centre stays inside
            // roughly half a line of that line's centre.
            val tolerance = if (lineHeight > 0f) lineHeight * .5f else Float.MAX_VALUE
            val lines = mutableListOf<MutableList<ImeOcrBlock>>()
            val centres = mutableListOf<Float>()
            visible.forEach { block ->
                val centre = if (block.height > 0f) (block.effectiveTop + block.effectiveBottom) / 2f else Float.NaN
                val line = lines.indices.lastOrNull { index ->
                    centre.isNaN() || centres[index].isNaN() || kotlin.math.abs(centres[index] - centre) <= tolerance
                } ?: -1
                if (line < 0) {
                    lines.add(mutableListOf(block))
                    centres.add(centre)
                } else {
                    lines[line].add(block)
                    if (centres[line].isNaN()) centres[line] = centre
                }
            }
            // Lines themselves are ordered by their vertical centre, so a block
            // that appears late in the payload cannot jump above the first line.
            val order = lines.indices.sortedBy { index ->
                if (centres[index].isNaN()) Float.MAX_VALUE else centres[index]
            }
            return order.flatMap { index ->
                lines[index].sortedWith(compareBy<ImeOcrBlock> { it.effectiveLeft }.thenBy { it.effectiveTop })
            }
        }

        /**
         * Parses the native `ime_ocr` payload. Accepts
         * `{"blocks":[{"text":"..","bounds":[l,t,r,b]}]}` or a bare array, and
         * ignores malformed entries instead of failing the whole capture. If a
         * block carries `quad` / `corners` / `corner_points`, the tilted quad is
         * preserved; bounds absent from the payload are derived from it.
         */
        fun parse(payload: String?): List<ImeOcrBlock> {
            if (payload.isNullOrBlank()) return emptyList()
            val array = runCatching {
                val trimmed = payload.trim()
                if (trimmed.startsWith("[")) JSONArray(trimmed) else JSONObject(trimmed).optJSONArray("blocks")
            }.getOrNull() ?: return emptyList()
            val blocks = (0 until array.length()).mapNotNull { index ->
                val item = array.optJSONObject(index) ?: return@mapNotNull null
                val text = item.optString("text").takeIf { it.isNotBlank() } ?: return@mapNotNull null
                val quad = parseQuad(item)
                val bounds = item.optJSONArray("bounds") ?: item.optJSONArray("box")
                fun at(position: Int): Float =
                    bounds?.takeIf { it.length() > position }?.optDouble(position, 0.0)?.toFloat() ?: 0f
                if (bounds != null) {
                    ImeOcrBlock(text, at(0), at(1), at(2), at(3), quad)
                } else if (quad != null) {
                    ImeOcrBlock(text, quad.left, quad.top, quad.right, quad.bottom, quad)
                } else {
                    ImeOcrBlock(text)
                }
            }
            return ordered(blocks)
        }

        private fun parseQuad(item: JSONObject): ImeOcrQuad? {
            val array = item.optJSONArray("quad")
                ?: item.optJSONArray("corners")
                ?: item.optJSONArray("corner_points")
                ?: return null
            val points = mutableListOf<ImeOcrPoint>()
            if (array.length() == 4 && array.optJSONArray(0) != null) {
                for (i in 0 until 4) {
                    val pair = array.optJSONArray(i) ?: return null
                    if (pair.length() < 2) return null
                    points.add(ImeOcrPoint(pair.optDouble(0).toFloat(), pair.optDouble(1).toFloat()))
                }
            } else if (array.length() == 4 && array.optJSONObject(0) != null) {
                for (i in 0 until 4) {
                    val p = array.optJSONObject(i) ?: return null
                    points.add(ImeOcrPoint(p.optDouble("x").toFloat(), p.optDouble("y").toFloat()))
                }
            } else if (array.length() == 8) {
                for (i in 0 until 4) {
                    points.add(ImeOcrPoint(array.optDouble(i * 2).toFloat(), array.optDouble(i * 2 + 1).toFloat()))
                }
            } else {
                return null
            }
            return ImeOcrQuad.fromPoints(points)
        }
    }
}

/** One selected OCR text box with its normalized `[x,y,w,h]` image coordinates. */
internal data class ImeOcrLayoutBox(
    val text: String,
    val x: Float,
    val y: Float,
    val w: Float,
    val h: Float,
) {
    fun annotation(): String = String.format(Locale.US, "[%.3f,%.3f,%.3f,%.3f] %s", x, y, w, h, text)
}

/**
 * Smart multi-column / multi-line merge of selected OCR blocks.
 *
 * Instead of blindly joining every block with a newline (which interleaves
 * newspaper columns and splits phrase fragments into one word per line), the
 * layout:
 * - groups fragments that share a horizontal band into one line, joining
 *   them with a space (or nothing between adjacent CJK glyphs);
 * - detects vertical whitespace channels and keeps real columns separate,
 *   emitting the left column first and separating columns with a blank line;
 * - emits a blank line between paragraphs when the vertical gap is large;
 * - exposes every selected box as normalized `[x,y,w,h]` for the polish model.
 */
internal data class ImeOcrLayout(
    val text: String,
    val boxes: List<ImeOcrLayoutBox>,
    val columns: Int = 1,
) {
    fun polishContext(): String = boxes.joinToString("\n") { it.annotation() }

    companion object {
        val Empty = ImeOcrLayout("", emptyList(), 1)

        private data class RawBox(val text: String, val left: Float, val top: Float, val right: Float, val bottom: Float) {
            val width: Float get() = (right - left).coerceAtLeast(0f)
            val height: Float get() = (bottom - top).coerceAtLeast(0f)
            val centerX: Float get() = (left + right) / 2f
        }

        fun from(
            blocks: List<ImeOcrBlock>,
            imageWidth: Int = 0,
            imageHeight: Int = 0,
            separator: String = "\n",
        ): ImeOcrLayout {
            val visible = blocks.filter { it.text.isNotBlank() }
            if (visible.isEmpty()) return Empty
            val extentW = if (imageWidth > 0) imageWidth.toFloat() else maxOf(visible.map { it.effectiveRight }.filter { it.isFinite() }.maxOrNull() ?: 1f, 1f)
            val extentH = if (imageHeight > 0) imageHeight.toFloat() else maxOf(visible.map { it.effectiveBottom }.filter { it.isFinite() }.maxOrNull() ?: 1f, 1f)
            val hasGeometry = visible.any { it.width > .5f && it.height > .5f }
            if (!hasGeometry || visible.size == 1) {
                val text = visible.joinToString(separator) { it.text.trim() }.trim()
                return ImeOcrLayout(text, visible.filter { it.hasUsableGeometry() }.map { normalizedBox(it.text.trim(), it.effectiveLeft, it.effectiveTop, it.effectiveRight, it.effectiveBottom, extentW, extentH) }, 1)
            }
            val heights = visible.map { it.height }.filter { it > .5f }.sorted()
            val lineHeight = heights.getOrElse(heights.size / 2) { 1f }.coerceAtLeast(1f)
            val entries = visible.map {
                RawBox(it.text.trim(), it.effectiveLeft, it.effectiveTop, it.effectiveRight, it.effectiveBottom)
            }
            val columns = splitColumns(entries, lineHeight)
            val parts = mutableListOf<String>()
            val ordered = mutableListOf<ImeOcrLayoutBox>()
            for (column in columns) {
                val lines = groupLines(column, lineHeight)
                val columnText = buildString {
                    lines.forEachIndexed { index, line ->
                        if (index > 0) {
                            val previousBottom = lines[index - 1].maxOf { it.bottom }
                            val gap = line.minOf { it.top } - previousBottom
                            append(if (gap > lineHeight * 2.6f) separator + separator else separator)
                        }
                        append(joinLine(line, lineHeight))
                    }
                }
                parts.add(columnText)
                lines.forEach { line ->
                    line.sortedBy { it.left }.forEach { box ->
                        if (box.left.isFinite() && box.top.isFinite() && box.right.isFinite() && box.bottom.isFinite() && box.width > .5f && box.height > .5f) {
                            ordered.add(normalizedBox(box.text, box.left, box.top, box.right, box.bottom, extentW, extentH))
                        }
                    }
                }
            }
            return ImeOcrLayout(parts.joinToString(separator + separator).trim(), ordered, columns.size)
        }

        private fun normalizedBox(
            text: String, left: Float, top: Float, right: Float, bottom: Float, extentW: Float, extentH: Float,
        ): ImeOcrLayoutBox = ImeOcrLayoutBox(
            text = text,
            x = (left / extentW).coerceIn(0f, 1f),
            y = (top / extentH).coerceIn(0f, 1f),
            w = ((right.coerceIn(0f, extentW) - left.coerceIn(0f, extentW)) / extentW).coerceIn(0f, 1f),
            h = ((bottom.coerceIn(0f, extentH) - top.coerceIn(0f, extentH)) / extentH).coerceIn(0f, 1f),
        )

        private fun ImeOcrBlock.hasUsableGeometry(): Boolean =
            effectiveLeft.isFinite() && effectiveTop.isFinite() && effectiveRight.isFinite() &&
                effectiveBottom.isFinite() && width > .5f && height > .5f

        /** Splits blocks across real vertical whitespace channels (columns). */
        private fun splitColumns(entries: List<RawBox>, lineHeight: Float, depth: Int = 0): List<List<RawBox>> {
            if (entries.size < 2 || depth >= 3) return listOf(entries)
            val sorted = entries.sortedBy { it.left }
            val intervals = mutableListOf<Pair<Float, Float>>()
            for (box in sorted) {
                if (intervals.isEmpty() || box.left > intervals.last().second) {
                    intervals.add(box.left to box.right)
                } else {
                    val last = intervals[intervals.size - 1]
                    intervals[intervals.size - 1] = last.first to maxOf(last.second, box.right)
                }
            }
            if (intervals.size < 2) return listOf(entries)
            val totalWidth = (sorted.maxOf { it.right } - sorted.minOf { it.left }).coerceAtLeast(1f)
            val minGap = maxOf(lineHeight * 1.5f, totalWidth * .06f)
            val candidates = (0 until intervals.size - 1).map { index ->
                val gapLeft = intervals[index].second
                val gapRight = intervals[index + 1].first
                Triple(gapLeft, gapRight, gapRight - gapLeft)
            }.filter { it.third > minGap }.sortedByDescending { it.third }
            for ((gapLeft, gapRight, _) in candidates) {
                val split = (gapLeft + gapRight) / 2f
                val left = entries.filter { it.centerX <= split }
                val right = entries.filter { it.centerX > split }
                if (left.isEmpty() || right.isEmpty()) continue
                val leftLines = groupLines(left, lineHeight).size
                val rightLines = groupLines(right, lineHeight).size
                // A single row of widely-spaced words is still one line, not a column.
                if (leftLines < 2 && rightLines < 2) continue
                val leftTop = left.minOf { it.top }
                val leftBottom = left.maxOf { it.bottom }
                val rightTop = right.minOf { it.top }
                val rightBottom = right.maxOf { it.bottom }
                val overlap = minOf(leftBottom, rightBottom) - maxOf(leftTop, rightTop)
                if (overlap <= lineHeight * .5f) continue
                return splitColumns(left, lineHeight, depth + 1) + splitColumns(right, lineHeight, depth + 1)
            }
            return listOf(entries)
        }

        /** Groups boxes sharing a vertical band into visual lines, top to bottom. */
        private fun groupLines(blocks: List<RawBox>, lineHeight: Float): List<List<RawBox>> {
            val sorted = blocks.sortedWith(compareBy<RawBox> { it.top }.thenBy { it.left })
            // Cache each band's bounds so segmented rows do not repeatedly scan
            // every fragment already assigned to a line.
            class Line(val boxes: MutableList<RawBox>, var top: Float, var bottom: Float)
            val lines = mutableListOf<Line>()
            for (box in sorted) {
                var bestIndex = -1
                var bestScore = Float.NEGATIVE_INFINITY
                for (index in lines.indices.reversed()) {
                    val line = lines[index]
                    val overlap = minOf(line.bottom, box.bottom) - maxOf(line.top, box.top)
                    val minHeight = minOf(box.height, line.bottom - line.top).coerceAtLeast(1f)
                    val ratio = overlap / minHeight
                    val centerDistance = abs((box.top + box.bottom) / 2f - (line.top + line.bottom) / 2f)
                    val sameLine = ratio > .45f || centerDistance <= lineHeight * .5f
                    if (sameLine && (ratio > bestScore || ratio == bestScore && index < bestIndex)) {
                        bestScore = ratio
                        bestIndex = index
                    }
                }
                if (bestIndex >= 0) {
                    val line = lines[bestIndex]
                    line.boxes.add(box)
                    line.top = minOf(line.top, box.top)
                    line.bottom = maxOf(line.bottom, box.bottom)
                } else lines.add(Line(mutableListOf(box), box.top, box.bottom))
            }
            return lines.sortedBy { it.top }.map { it.boxes }
        }

        private fun joinLine(line: List<RawBox>, lineHeight: Float): String {
            val sorted = line.sortedBy { it.left }
            val builder = StringBuilder()
            var previous: RawBox? = null
            for (box in sorted) {
                val prev = previous
                if (prev != null) {
                    val gap = box.left - prev.right
                    val cjkAdjacent = isCjk(prev.text.lastOrNull()) && isCjk(box.text.firstOrNull())
                    val separator = when {
                        gap <= lineHeight * .15f -> ""
                        cjkAdjacent && gap <= lineHeight * .9f -> ""
                        else -> " "
                    }
                    builder.append(separator)
                }
                builder.append(box.text)
                previous = box
            }
            return builder.toString()
        }

        private fun isCjk(c: Char?): Boolean {
            if (c == null) return false
            val code = c.code
            return code in 0x4E00..0x9FFF || code in 0x3400..0x4DBF ||
                code in 0x3040..0x30FF || code in 0xAC00..0xD7AF ||
                code in 0x3000..0x303F || code in 0xF900..0xFAFF
        }
    }
}

/** What the OCR layer needs before a capture can produce text. */
internal sealed interface ImeOcrReadiness {
    data object Ready : ImeOcrReadiness
    data class NeedsModel(val message: String, val model: String) : ImeOcrReadiness
    data class NeedsPermission(val message: String) : ImeOcrReadiness
    data class Unavailable(val message: String) : ImeOcrReadiness

    val ready: Boolean get() = this === Ready
}

/** Local weights contract; a capture is never attempted without a complete model. */
internal object ImeOcrModel {
    const val NAME = "openless-ocr-zh-v1"

    /** Declared by whoever installs the weights; never fabricated here. */
    fun directory(context: Context): File = File(File(context.filesDir, "ocr-model"), NAME)

    fun manifest(context: Context): File = File(directory(context), "manifest.json")

    fun ready(context: Context): Boolean = missing(context).isEmpty()

    /** Names of the manifest and the files it declares that are absent or empty. */
    fun missing(context: Context): List<String> {
        val manifest = manifest(context)
        if (!manifest.isFile || manifest.length() == 0L) return listOf(manifest.name)
        val declared = runCatching { JSONObject(manifest.readText()).optJSONArray("files") }.getOrNull()
            ?: return listOf(manifest.name)
        val missing = mutableListOf<String>()
        for (index in 0 until declared.length()) {
            val name = declared.optJSONObject(index)?.optString("name").orEmpty()
            if (name.isBlank() || name.contains('/') || name.contains("..")) {
                missing.add("manifest")
                continue
            }
            val expected = declared.optJSONObject(index)?.optLong("bytes", 0L) ?: 0L
            val target = File(directory(context), name)
            if (!target.isFile || target.length() == 0L || (expected > 0L && target.length() != expected)) missing.add(name)
        }
        if (declared.length() == 0) missing.add(manifest.name)
        return missing.distinct()
    }

    fun message(context: Context): String {
        val host = "拍照输入需要本地 OCR 模型（$NAME）。"
        val missing = missing(context)
        if (missing.isEmpty()) return host
        val names = missing.take(3).joinToString("、")
        val suffix = if (missing.size > 3) " 等 ${missing.size} 项" else ""
        return "$host 缺少 $names$suffix；请把模型权重放入 ${directory(context).absolutePath} 后点“重试检测”。"
    }
}

/** OCR backend seam: native bridge today, a fake in tests. */
internal interface ImeOcrEngine {
    fun readiness(): ImeOcrReadiness
    fun recognize(bitmap: Bitmap, callback: (Result<List<ImeOcrBlock>>) -> Unit)
    /** Loads/caches the recognizer so the first capture does not pay cold start. */
    fun warmUp() = Unit
    /** Releases worker resources; default no-op for stateless engines. */
    fun close() = Unit
}

/**
 * Bridges to the native `ime_ocr` command. Every failure mode (missing
 * weights, unsupported build, broken library) degrades to a readable
 * readiness message instead of an exception on the UI thread.
 */
internal class ImeNativeOcrEngine(private val context: Context) : ImeOcrEngine {
    override fun readiness(): ImeOcrReadiness {
        if (!ImeOcrModel.ready(context)) return ImeOcrReadiness.NeedsModel(ImeOcrModel.message(context), ImeOcrModel.NAME)
        val response = runCatching {
            JSONObject(OpenLessNative.nativeInvoke(COMMAND, JSONObject().put("op", "capability").toString()))
        }.getOrElse {
            return ImeOcrReadiness.Unavailable("本地识别内核不可用：${it.message ?: it.javaClass.simpleName}")
        }
        if (!response.optBoolean("ok")) {
            val error = response.optString("error").ifBlank { "本地识别内核未就绪" }
            return ImeOcrReadiness.NeedsModel("$error（模型 ${ImeOcrModel.NAME}）", ImeOcrModel.NAME)
        }
        val value = response.optJSONObject("value")
        if (value != null && value.has("ready") && !value.optBoolean("ready")) {
            val detail = value.optString("message").ifBlank { ImeOcrModel.message(context) }
            return ImeOcrReadiness.NeedsModel(detail, ImeOcrModel.NAME)
        }
        return ImeOcrReadiness.Ready
    }

    override fun recognize(bitmap: Bitmap, callback: (Result<List<ImeOcrBlock>>) -> Unit) {
        val readiness = readiness()
        if (!readiness.ready) {
            callback(Result.failure(IllegalStateException(message(readiness))))
            return
        }
        executor.execute {
            val result = runCatching {
                val encoded = ByteArrayOutputStream().use { output ->
                    bitmap.compress(Bitmap.CompressFormat.JPEG, 88, output)
                    output.toByteArray()
                }
                val args = JSONObject()
                    .put("op", "recognize")
                    .put("width", bitmap.width)
                    .put("height", bitmap.height)
                    .put("image", android.util.Base64.encodeToString(encoded, android.util.Base64.NO_WRAP))
                val response = JSONObject(OpenLessNative.nativeInvoke(COMMAND, args.toString()))
                check(response.optBoolean("ok")) {
                    response.optString("error").ifBlank { "识别失败" }
                }
                ImeOcrBlock.parse(response.opt("value")?.toString())
            }
            callback(result)
        }
    }

    private fun message(readiness: ImeOcrReadiness): String = when (readiness) {
        ImeOcrReadiness.Ready -> ""
        is ImeOcrReadiness.NeedsModel -> readiness.message
        is ImeOcrReadiness.NeedsPermission -> readiness.message
        is ImeOcrReadiness.Unavailable -> readiness.message
    }

    override fun close() { executor.shutdown() }

    private val executor = java.util.concurrent.Executors.newSingleThreadExecutor { task ->
        Thread(task, "OpenLessOcr").apply { isDaemon = true }
    }

    internal companion object {
        const val COMMAND = "ime_ocr"
    }
}

/**
 * User-selected subset of recognised blocks. Ordering and the inserted text
 * always come from reading order, never from the tap order.
 */
internal class ImeOcrSelection(
    blocks: List<ImeOcrBlock>,
    private val initiallySelected: Boolean = true,
    private val imageWidth: Int = 0,
    private val imageHeight: Int = 0,
) {
    val blocks: List<ImeOcrBlock> = blocks
    private val selected = BooleanArray(blocks.size) { initiallySelected }

    val size: Int get() = blocks.size
    val selectedCount: Int get() = selected.count { it }

    fun isSelected(index: Int): Boolean = selected.getOrElse(index) { false }

    fun setSelected(index: Int, value: Boolean) {
        if (index in selected.indices) selected[index] = value
    }

    fun toggle(index: Int): Boolean {
        if (index !in selected.indices) return false
        selected[index] = !selected[index]
        return selected[index]
    }

    fun selectAll(value: Boolean = true) = selected.fill(value)

    private fun selectedBlocks(): List<ImeOcrBlock> =
        blocks.filterIndexed { index, _ -> selected[index] }

    /** Smart multi-column / multi-line layout for the current selection. */
    fun layout(separator: String = "\n"): ImeOcrLayout =
        ImeOcrLayout.from(selectedBlocks(), imageWidth, imageHeight, separator)

    /** Selected blocks in reading order with smart line/column merging. */
    fun text(separator: String = "\n"): String = layout(separator).text

    /** Selected boxes as normalized `[x,y,w,h]` notes for the polish model. */
    fun polishContext(): String = layout().polishContext()

    val canInsert: Boolean get() = text().isNotEmpty()
}

/**
 * OCR polish runner that carries the selected text boxes' normalized
 * coordinates into the polish model prompt. The camera card cannot modify the
 * shared clipboard polish pipeline, so it drives the same native
 * `ime_clipboard_polish_control` command directly and passes a layout
 * annotation alongside the recognized text. Any failure returns null so the
 * caller keeps the raw selection instead of losing the user's text.
 */
/** Discriminable OCR-polish failure reasons. Never carries raw error text, user text or config. */
internal enum class ImeOcrPolishFailure { NOT_CONFIGURED, NETWORK_UNAVAILABLE, REQUEST_FAILED, NO_RESULT, TEXT_TOO_LONG }

/** Result of one OCR polish attempt; [Outcome.Failed] only holds a [ImeOcrPolishFailure] code. */
internal sealed interface ImeOcrPolishOutcome {
    data class Success(val text: String) : ImeOcrPolishOutcome
    data class Failed(val reason: ImeOcrPolishFailure) : ImeOcrPolishOutcome
}

internal object ImeOcrPolish {
    private const val CONTROL = "ime_clipboard_polish_control"
    private const val TIMEOUT_MS = 30_000L
    private const val POLL_MS = 80L
    internal const val MAX_PROMPT_BYTES = 12_000

    /**
     * Test seam (outcome form): receives original text, the full prompt and
     * completion. Prefer [runnerOutcomeForTest]; [runnerForTest] is kept as
     * the legacy String? seam so pre-existing card tests compile unchanged
     * (a null legacy result maps to a generic REQUEST_FAILED outcome).
     */
    @Volatile internal var runnerOutcomeForTest: ((String, String, (ImeOcrPolishOutcome) -> Unit) -> Unit)? = null
    @Volatile internal var runnerForTest: ((String, String, (String?) -> Unit) -> Unit)? = null

    /** Fixed user-facing copy per reason; original is always kept and insertable. */
    internal fun failureMessage(reason: ImeOcrPolishFailure, english: Boolean = false): String = when (reason) {
        ImeOcrPolishFailure.NOT_CONFIGURED ->
            if (english) "Polish isn’t configured; original kept — insert it directly" else "润色未配置，原文已保留，可直接上屏"
        ImeOcrPolishFailure.NETWORK_UNAVAILABLE ->
            if (english) "Could not reach the polish service; original kept — insert it directly or retry" else "润色服务不可达，原文已保留，可直接上屏或重试"
        ImeOcrPolishFailure.REQUEST_FAILED ->
            if (english) "Polish request failed; original kept — insert it directly or retry" else "润色请求失败，原文已保留，可直接上屏或重试"
        ImeOcrPolishFailure.NO_RESULT ->
            if (english) "Polish returned no result; original kept — insert it directly or retry" else "润色无结果，原文已保留，可直接上屏或重试"
        ImeOcrPolishFailure.TEXT_TOO_LONG ->
            if (english) "Selection is too long to polish; original kept — insert it directly" else "选中内容过长，无法润色，原文已保留，可直接上屏"
    }

    /**
     * Allowlist-maps a native numeric/code error string to a failure code.
     * Unknown strings become REQUEST_FAILED; raw text is never propagated.
     */
    internal fun classifyNativeError(rawError: String?): ImeOcrPolishFailure {
        val code = rawError?.trim()?.lowercase().orEmpty()
        if (code.isEmpty()) return ImeOcrPolishFailure.REQUEST_FAILED
        val notConfigured = listOf(
            "not_configured", "not configured", "missing_config", "config_missing", "unconfigured",
            "no_api_key", "missing_api_key", "api_key_missing", "missing_endpoint", "endpoint_missing",
            "missing_credential", "no_credential", "credential_missing", "not_set_up", "not setup",
        )
        if (notConfigured.any(code::contains)) return ImeOcrPolishFailure.NOT_CONFIGURED
        val network = listOf(
            "network", "offline", "no_internet", "no internet", "unreachable", "dns", "connect",
            "socket", "timed out", "timeout", "unknownhost", "connection refused", "broken pipe",
        )
        if (network.any(code::contains)) return ImeOcrPolishFailure.NETWORK_UNAVAILABLE
        return ImeOcrPolishFailure.REQUEST_FAILED
    }

    /**
     * Network reachability is deliberately never preflighted here.
     * Requiring `ACCESS_NETWORK_STATE` / a validated-internet capability would
     * wrongly block offline, LAN and self-hosted polish endpoints, whose
     * reachability only the real request can tell. Always true so callers
     * attempt the request and classify its actual outcome (timeout /
     * connection failure / HTTP / parse) via [classifyNativeError]/[reasonFor].
     */
    internal fun isNetworkAvailable(context: Context): Boolean = true

    /** Carries only a failure code; never a native message (which may echo config or user text). */
    private class NativeFailure(val reason: ImeOcrPolishFailure) : Exception(reason.name)

    internal fun reasonFor(error: Throwable): ImeOcrPolishFailure = when (error) {
        is NativeFailure -> error.reason
        is java.net.UnknownHostException, is java.net.ConnectException, is java.net.SocketTimeoutException,
        is java.net.SocketException -> ImeOcrPolishFailure.NETWORK_UNAVAILABLE
        is IllegalStateException -> runCatching { ImeOcrPolishFailure.valueOf(error.message.orEmpty()) }
            .getOrElse { classifyNativeError(error.message) }
        else -> ImeOcrPolishFailure.REQUEST_FAILED
    }

    /** Builds the polish prompt carrying per-box normalized `[x,y,w,h]` context. */
    fun buildPrompt(text: String, layout: ImeOcrLayout): String {
        if (text != layout.text) return text
        val context = layout.polishContext()
        if (context.isBlank()) return text
        return buildString {
            append("下面这段文字由 OCR 从照片识别得到，附有每个文本框的归一化坐标 [x,y,w,h]")
            append("（以图片左上角为原点，x/y/w/h 是相对图片宽高的 0~1 比例；同一行按 x 递增，")
            append("同一栏按 y 递增，分栏之间以空行分隔）。请据此理解分栏与段落结构。\n")
            append("要求：保持原有分栏、换行和段落结构，只输出润色后的正文；")
            append("不要输出坐标、说明、标题或任何标记。\n\n")
            append("【OCR 文本】\n").append(text).append("\n\n")
            append("【版面坐标】\n").append(context)
        }
    }

    internal class Request internal constructor(private val cancelAction: () -> Unit) {
        fun cancel() = cancelAction()
    }

    fun polish(text: String, layout: ImeOcrLayout, onDone: (String?) -> Unit): Request =
        polishOutcome(text, layout, null) { outcome ->
            onDone((outcome as? ImeOcrPolishOutcome.Success)?.text)
        }

    fun polishOutcome(
        text: String,
        layout: ImeOcrLayout,
        context: Context?,
        onDone: (ImeOcrPolishOutcome) -> Unit,
    ): Request {
        val cancelled = java.util.concurrent.atomic.AtomicBoolean(false)
        val request = Request { cancelled.set(true) }
        fun deliver(outcome: ImeOcrPolishOutcome) {
            if (!cancelled.get()) onDone(outcome)
        }
        val prompt = buildPrompt(text, layout)
            runnerOutcomeForTest?.let { runner ->
                runCatching { runner(text, prompt) { if (!cancelled.get()) onDone(it) } }
                    .onFailure { deliver(ImeOcrPolishOutcome.Failed(reasonFor(it))) }
                return request
            }
            runnerForTest?.let { runner ->
                runCatching {
                    runner(text, prompt) { legacy ->
                        if (!cancelled.get()) {
                            onDone(
                                if (legacy == null) ImeOcrPolishOutcome.Failed(ImeOcrPolishFailure.REQUEST_FAILED)
                                else ImeOcrPolishOutcome.Success(legacy)
                            )
                        }
                    }
                }.onFailure { deliver(ImeOcrPolishOutcome.Failed(reasonFor(it))) }
                return request
            }
            if (prompt.toByteArray(Charsets.UTF_8).size > MAX_PROMPT_BYTES) {
                deliver(ImeOcrPolishOutcome.Failed(ImeOcrPolishFailure.TEXT_TOO_LONG))
                return request
            }
            // No network preflight: offline/LAN/self-hosted endpoints must be
            // attempted; only the native request's real result is classified.
            // ([context] kept for call-site compatibility.)
            java.util.concurrent.CompletableFuture.supplyAsync<ImeOcrPolishOutcome> {
            val id = java.util.UUID.randomUUID().toString()
            fun control(action: String, args: org.json.JSONObject = org.json.JSONObject()): String? {
                args.put("id", id).put("action", action)
                val response = org.json.JSONObject(OpenLessNative.nativeInvoke(CONTROL, args.toString()))
                if (!response.optBoolean("ok")) throw NativeFailure(classifyNativeError(response.optString("error")))
                return if (response.isNull("value")) null else response.getString("value")
            }
            try {
                control("start", org.json.JSONObject().put("text", prompt))
                var polished: String? = null
                val deadline = System.nanoTime() + TIMEOUT_MS * 1_000_000L
                while (polished == null) {
                    if (cancelled.get() || Thread.currentThread().isInterrupted) break
                    if (System.nanoTime() >= deadline) break
                    val polled = control("poll")
                    if (polled.isNullOrBlank()) Thread.sleep(POLL_MS) else polished = polled
                }
                val cleaned = cleanPolished(polished)
                if (cleaned == null) ImeOcrPolishOutcome.Failed(ImeOcrPolishFailure.NO_RESULT)
                else ImeOcrPolishOutcome.Success(cleaned)
            } catch (error: Throwable) {
                ImeOcrPolishOutcome.Failed(reasonFor(error))
            } finally {
                runCatching { control("cancel") }
            }
        }.whenComplete { result, error ->
            if (!cancelled.get()) onDone(
                when {
                    error == null && result != null -> result
                    error != null -> ImeOcrPolishOutcome.Failed(reasonFor(error))
                    else -> ImeOcrPolishOutcome.Failed(ImeOcrPolishFailure.NO_RESULT)
                }
            )
        }
        return request
    }

    /** Strips any echoed prompt scaffolding so only the polished body remains. */
    internal fun cleanPolished(value: String?): String? {
        var text = value?.trim().orEmpty()
        if (text.isEmpty()) return null
        val marker = "【OCR 文本】"
        val start = text.indexOf(marker)
        if (start >= 0) {
            val after = text.substring(start + marker.length).trimStart('\n', '\r', ' ', '\t')
            val end = after.indexOf("【版面坐标】")
            text = (if (end >= 0) after.substring(0, end) else after).trim()
        }
        val coordinate = Regex("""^[-•*]?\s*\[\s*\d*\.\d+\s*,\s*\d*\.\d+\s*,\s*\d*\.\d+\s*,\s*\d*\.\d+\s*\]""")
        val lines = text.lines().filterNot { line ->
            val trimmed = line.trim()
            trimmed.startsWith("【版面坐标】") || trimmed.startsWith("【OCR 文本】") ||
                trimmed.startsWith("下面这段文字由 OCR") || trimmed.startsWith("要求：保持原有") ||
                coordinate.containsMatchIn(trimmed)
        }
        val cleaned = lines.joinToString("\n").trim()
        return cleaned.ifEmpty { null }
    }
}
