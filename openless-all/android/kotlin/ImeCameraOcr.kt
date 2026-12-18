package com.openless.app

import android.content.Context
import android.graphics.Bitmap
import org.json.JSONArray
import org.json.JSONObject
import java.io.ByteArrayOutputStream
import java.io.File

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
) {
    val width: Float get() = (right - left).coerceAtLeast(0f)
    val height: Float get() = (bottom - top).coerceAtLeast(0f)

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
                val centre = if (block.height > 0f) (block.top + block.bottom) / 2f else Float.NaN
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
            return order.flatMap { index -> lines[index].sortedBy { it.left } }
        }

        /**
         * Parses the native `ime_ocr` payload. Accepts
         * `{"blocks":[{"text":"..","bounds":[l,t,r,b]}]}` or a bare array, and
         * ignores malformed entries instead of failing the whole capture.
         */
        fun parse(payload: String?): List<ImeOcrBlock> {
            if (payload.isNullOrBlank()) return emptyList()
            val array = runCatching {
                val trimmed = payload.trim()
                if (trimmed.startsWith("[")) JSONArray(trimmed) else JSONObject(trimmed).optJSONArray("blocks")
            }.getOrNull() ?: return emptyList()
            if (array == null) return emptyList()
            val blocks = (0 until array.length()).mapNotNull { index ->
                val item = array.optJSONObject(index) ?: return@mapNotNull null
                val text = item.optString("text").takeIf { it.isNotBlank() } ?: return@mapNotNull null
                val bounds = item.optJSONArray("bounds") ?: item.optJSONArray("box")
                fun at(position: Int): Float =
                    bounds?.takeIf { it.length() > position }?.optDouble(position, 0.0)?.toFloat() ?: 0f
                ImeOcrBlock(text, at(0), at(1), at(2), at(3))
            }
            return ordered(blocks)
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

    /** Selected blocks in reading order, one per line. */
    fun text(separator: String = "\n"): String =
        blocks.filterIndexed { index, _ -> selected[index] }.joinToString(separator) { it.text.trim() }.trim()

    val canInsert: Boolean get() = text().isNotEmpty()
}
