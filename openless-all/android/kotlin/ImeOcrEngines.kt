package com.openless.app

import ai.onnxruntime.OnnxTensor
import ai.onnxruntime.OrtEnvironment
import ai.onnxruntime.OrtSession
import android.content.Context
import android.graphics.Bitmap
import android.util.Log
import java.io.File
import java.nio.FloatBuffer
import java.util.concurrent.Executors
import kotlin.math.max
import kotlin.math.roundToInt

/** The last task owns teardown; no submission can race past it. */
internal class ImeOcrWorker(private val cleanup: () -> Unit) {
    private val executor = Executors.newSingleThreadExecutor { task ->
        Thread(task, "OpenLessPpOcr").apply { isDaemon = true }
    }
    @Volatile private var closed = false

    @Synchronized fun submit(task: () -> Unit): Boolean {
        if (closed) return false
        executor.execute { task() }
        return true
    }

    fun checkOpen() = check(!closed) { "OCR worker closed" }

    @Synchronized fun close() {
        if (closed) return
        closed = true
        executor.execute { cleanup() }
        executor.shutdown()
    }
}

/**
 * PP-OCRv6 ONNX adapter (detection DBNet + recognition SVTR/CTC).
 *
 * Model contract (filesDir/ocr-model/openless-ocr-zh-v1/, see [ImeOcrModel]):
 * - `det.onnx`  : input NCHW float32 (640x640), output probability map.
 * - `rec.onnx`  : input NCHW float32 3x48xW, output logits [1, T, C] (CTC).
 * - `dict.txt`  : one character per line; line 0 is the CTC blank.
 * - `manifest.json` declares the files above; only used when ready.
 *
 * The pure helpers ([decodeCtc], [boxesFromProbability], [chwFloats]) are
 * unit-tested without a runtime. When the weights are absent this engine
 * simply reports NeedsModel and the factory falls back to ML Kit.
 */
internal class ImePpOcrOnnxEngine(
    private val context: Context,
    private val dictionary: List<String> = readDictionary(context),
) : ImeOcrEngine {

    private var detSession: OrtSession? = null
    private var recSession: OrtSession? = null
    private val worker = ImeOcrWorker {
        runCatching { detSession?.close() }
        detSession = null
        runCatching { recSession?.close() }
        recSession = null
    }

    override fun close() = worker.close()

    /** Pre-loads the detection/recognition sessions on the worker thread. */
    override fun warmUp() {
        if (!readiness().ready) return
        worker.submit { runCatching { sessions() } }
    }

    override fun readiness(): ImeOcrReadiness {
        val appContext = context.applicationContext
        if (!ImeOcrModel.ready(appContext)) {
            return ImeOcrReadiness.NeedsModel(ImeOcrModel.message(appContext), ImeOcrModel.NAME)
        }
        if (dictionary.isEmpty()) {
            return ImeOcrReadiness.NeedsModel(
                "OCR 字典缺失（${File(ImeOcrModel.directory(appContext), DICT_MODEL).absolutePath}）",
                ImeOcrModel.NAME)
        }
        return ImeOcrReadiness.Ready
    }

    override fun recognize(bitmap: Bitmap, callback: (Result<List<ImeOcrBlock>>) -> Unit) {
        val readiness = readiness()
        if (!readiness.ready) {
            callback(Result.failure(IllegalStateException(readinessMessage(readiness))))
            return
        }
        val accepted = worker.submit {
            callback(runCatching { recognizeBlocking(bitmap) })
        }
        if (!accepted) callback(Result.failure(IllegalStateException("OCR worker closed")))
    }

    private fun recognizeBlocking(bitmap: Bitmap): List<ImeOcrBlock> {
        val (detection, recognition) = sessions()
        val resized = resizeTo(bitmap, DET_SIZE)
        try {
            val probability = runDetection(env(), detection, resized)
            val boxes = boxesFromProbability(probability, DET_SIZE, DET_SIZE,
                bitmap.width, bitmap.height)
            val blocks = boxes.mapNotNull { box ->
                val crop = cropBitmap(bitmap, box)
                try {
                    val text = runRecognition(env(), recognition, crop)
                    if (text.isBlank()) null
                    else ImeOcrBlock(text, box.left, box.top, box.right, box.bottom)
                } finally {
                    if (crop !== bitmap) crop.recycle()
                }
            }
            return ImeOcrBlock.ordered(blocks)
        } finally {
            if (resized !== bitmap) resized.recycle()
        }
    }

    private fun env(): OrtEnvironment = OrtEnvironment.getEnvironment()

    /** Loads and caches both ONNX sessions once; reused by [warmUp] and captures. */
    private fun sessions(): Pair<OrtSession, OrtSession> {
        worker.checkOpen()
        val existingDet = detSession
        val existingRec = recSession
        if (existingDet != null && existingRec != null) return existingDet to existingRec
        val directory = ImeOcrModel.directory(context.applicationContext)
        val environment = env()
        val det = loadSession(environment, File(directory, DET_MODEL)) ?: error("检测模型加载失败")
        val rec = loadSession(environment, File(directory, REC_MODEL)) ?: run {
            runCatching { det.close() }
            error("识别模型加载失败")
        }
        detSession = det
        recSession = rec
        return det to rec
    }

    private fun loadSession(env: OrtEnvironment, file: File): OrtSession? =
        runCatching {
            OrtSession.SessionOptions().use { options ->
                options.setIntraOpNumThreads(2)
                env.createSession(file.absolutePath, options)
            }
        }.getOrElse {
            Log.w(TAG, "failed to load ONNX session ${file.name}", it)
            null
        }

    private fun runDetection(env: OrtEnvironment, session: OrtSession, bitmap: Bitmap): FloatArray {
        val input = FloatBuffer.wrap(chwFloats(bitmap, DET_SIZE, DET_SIZE))
        return OnnxTensor.createTensor(env, input,
            longArrayOf(1, 3, DET_SIZE.toLong(), DET_SIZE.toLong())).use { tensor ->
            session.run(mapOf(firstInputName(session) to tensor)).use { result ->
                flattenFloats(result[0].value)
            }
        }
    }

    private fun runRecognition(env: OrtEnvironment, session: OrtSession, bitmap: Bitmap): String {
        val width = if (bitmap.height <= 0) 32
            else (bitmap.width * REC_HEIGHT / bitmap.height / 8 * 8).coerceIn(32, 320)
        val input = FloatBuffer.wrap(chwFloats(bitmap, width, REC_HEIGHT))
        return OnnxTensor.createTensor(env, input,
            longArrayOf(1, 3, REC_HEIGHT.toLong(), width.toLong())).use { tensor ->
            session.run(mapOf(firstInputName(session) to tensor)).use { result ->
                val logits = flattenFloats(result[0].value)
                val classes = max(1, dictionary.size)
                val steps = if (classes == 0) 0 else logits.size / classes
                decodeCtc(logits, steps, classes, dictionary)
            }
        }
    }

    private fun firstInputName(session: OrtSession): String =
        session.inputNames.firstOrNull() ?: "input"

    private fun readinessMessage(readiness: ImeOcrReadiness): String = when (readiness) {
        ImeOcrReadiness.Ready -> ""
        is ImeOcrReadiness.NeedsModel -> readiness.message
        is ImeOcrReadiness.NeedsPermission -> readiness.message
        is ImeOcrReadiness.Unavailable -> readiness.message
    }

    companion object {
        const val DET_MODEL = "det.onnx"
        const val REC_MODEL = "rec.onnx"
        const val DICT_MODEL = "dict.txt"
        const val DET_SIZE = 640
        const val REC_HEIGHT = 48
        const val DET_THRESHOLD = 0.3f
        const val MIN_BOX_FRACTION = 0.0005f
        const val MIN_BOX_PIXELS = 8
        private const val TAG = "ImePpOcrOnnx"

        internal fun readDictionary(context: Context): List<String> {
            val file = File(ImeOcrModel.directory(context.applicationContext), DICT_MODEL)
            if (!file.isFile) return emptyList()
            return runCatching { file.readLines(Charsets.UTF_8) }.getOrDefault(emptyList())
                .map { it.trimEnd('\r') }
        }

        /** NCHW float tensor with PP-OCR mean/std normalisation. */
        internal fun chwFloats(bitmap: Bitmap, width: Int, height: Int): FloatArray {
            val scaled = if (bitmap.width == width && bitmap.height == height) bitmap
                else Bitmap.createScaledBitmap(bitmap, width, height, true)
            try {
                val pixels = IntArray(width * height)
                scaled.getPixels(pixels, 0, width, 0, 0, width, height)
                val out = FloatArray(3 * width * height)
                val plane = width * height
                for (i in pixels.indices) {
                    val pixel = pixels[i]
                    out[i] = (((pixel shr 16) and 0xFF) / 255f - 0.485f) / 0.229f
                    out[plane + i] = (((pixel shr 8) and 0xFF) / 255f - 0.456f) / 0.224f
                    out[2 * plane + i] = (((pixel shr 0) and 0xFF) / 255f - 0.406f) / 0.225f
                }
                return out
            } finally {
                if (scaled !== bitmap) scaled.recycle()
            }
        }

        internal fun flattenFloats(value: Any?): FloatArray = when (value) {
            is FloatArray -> value
            is Array<*> -> {
                val parts = value.map { flattenFloats(it) }
                FloatArray(parts.sumOf { it.size }).also { out ->
                    var offset = 0
                    for (part in parts) { part.copyInto(out, offset); offset += part.size }
                }
            }
            is Float -> floatArrayOf(value)
            else -> FloatArray(0)
        }

        /**
         * CTC greedy decode. [dictionary] line 0 is the blank; class index
         * `c` maps to `dictionary[c]`. Repeats collapse, blanks drop.
         */
        internal fun decodeCtc(logits: FloatArray, steps: Int, classes: Int,
                               dictionary: List<String>): String {
            if (steps <= 0 || classes <= 0 || logits.size < steps * classes) return ""
            val out = StringBuilder()
            var previous = -1
            for (step in 0 until steps) {
                var best = 0
                var bestValue = logits[step * classes]
                for (c in 1 until classes) {
                    val candidate = logits[step * classes + c]
                    if (candidate > bestValue) { bestValue = candidate; best = c }
                }
                if (best != previous && best != 0) {
                    val text = dictionary.getOrNull(best)
                    if (!text.isNullOrEmpty()) out.append(text)
                }
                previous = best
            }
            return out.toString()
        }

        /**
         * Thresholds the DB probability map, flood-fills connected text
         * regions and maps their boxes back to original bitmap coordinates
         * in reading order. Returned blocks carry empty text (crop boxes).
         */
        internal fun boxesFromProbability(
            probability: FloatArray, mapWidth: Int, mapHeight: Int,
            originalWidth: Int, originalHeight: Int, threshold: Float = DET_THRESHOLD,
        ): List<ImeOcrBlock> {
            if (mapWidth <= 0 || mapHeight <= 0 || probability.size < mapWidth * mapHeight) {
                return emptyList()
            }
            if (originalWidth <= 0 || originalHeight <= 0) return emptyList()
            val visited = BooleanArray(mapWidth * mapHeight)
            val scaleX = originalWidth.toFloat() / mapWidth
            val scaleY = originalHeight.toFloat() / mapHeight
            val minArea = max(mapWidth * mapHeight * MIN_BOX_FRACTION, MIN_BOX_PIXELS.toFloat())
            val boxes = mutableListOf<ImeOcrBlock>()
            fun index(x: Int, y: Int) = y * mapWidth + x
            for (y in 0 until mapHeight) {
                for (x in 0 until mapWidth) {
                    val start = index(x, y)
                    if (visited[start] || probability[start] < threshold) continue
                    var minX = x; var maxX = x; var minY = y; var maxY = y; var area = 0
                    val stack = ArrayDeque<Int>().apply { addLast(start) }
                    visited[start] = true
                    while (stack.isNotEmpty()) {
                        val current = stack.removeLast()
                        area++
                        val cx = current % mapWidth
                        val cy = current / mapWidth
                        if (cx < minX) minX = cx
                        if (cx > maxX) maxX = cx
                        if (cy < minY) minY = cy
                        if (cy > maxY) maxY = cy
                        for (dy in -1..1) {
                            for (dx in -1..1) {
                                val nx = cx + dx; val ny = cy + dy
                                if (nx !in 0 until mapWidth || ny !in 0 until mapHeight) continue
                                val n = index(nx, ny)
                                if (!visited[n] && probability[n] >= threshold) {
                                    visited[n] = true
                                    stack.addLast(n)
                                }
                            }
                        }
                    }
                    if (area < minArea) continue
                    boxes.add(ImeOcrBlock("x", minX * scaleX, minY * scaleY,
                        (maxX + 1) * scaleX, (maxY + 1) * scaleY))
                }
            }
            return ImeOcrBlock.ordered(boxes).map {
                ImeOcrBlock("", it.left, it.top, it.right, it.bottom)
            }
        }

        internal fun cropBitmap(source: Bitmap, box: ImeOcrBlock): Bitmap {
            val left = box.left.roundToInt().coerceIn(0, max(0, source.width - 1))
            val top = box.top.roundToInt().coerceIn(0, max(0, source.height - 1))
            val right = box.right.roundToInt().coerceIn(left + 1, source.width)
            val bottom = box.bottom.roundToInt().coerceIn(top + 1, source.height)
            return Bitmap.createBitmap(source, left, top, right - left, bottom - top)
        }

        internal fun resizeTo(source: Bitmap, size: Int): Bitmap =
            if (source.width == size && source.height == size) source
            else Bitmap.createScaledBitmap(source, size, size, true)
    }
}

/** Picks the OCR engine: bundled PP-OCRv6 ONNX when its weights are installed, ML Kit otherwise. */
internal object ImeOcrEngineFactory {
    fun create(context: Context): ImeOcrEngine {
        val appContext = context.applicationContext
        if (ImeOcrModel.ready(appContext)) {
            val pp = runCatching { ImePpOcrOnnxEngine(appContext) }.getOrNull()
            if (pp != null && pp.readiness().ready) return pp
        }
        val mlKit = ImeMlKitOcrEngine(appContext)
        if (mlKit.readiness().ready) return mlKit
        // Last resort: the native bridge engine reports a readable
        // NeedsModel/Unavailable message instead of pretending to work.
        return ImeCompositeOcrEngine(listOf(mlKit, ImeNativeOcrEngine(appContext)))
    }

    private const val TAG = "ImeOcrEngineFactory"
}

/**
 * Tries engines in order: the first Ready engine handles recognition;
 * blocked engines are skipped. When none is ready the first engine's
 * (most actionable) message is surfaced.
 */
internal class ImeCompositeOcrEngine(private val engines: List<ImeOcrEngine>) : ImeOcrEngine {
    override fun close() { engines.forEach { runCatching { it.close() } } }
    override fun readiness(): ImeOcrReadiness {
        var firstBlock: ImeOcrReadiness? = null
        for (engine in engines) {
            val readiness = runCatching { engine.readiness() }.getOrElse {
                ImeOcrReadiness.Unavailable("识别引擎不可用：${it.message ?: it.javaClass.simpleName}")
            }
            if (readiness.ready) return ImeOcrReadiness.Ready
            if (firstBlock == null) firstBlock = readiness
        }
        return firstBlock ?: ImeOcrReadiness.Unavailable("没有可用的 OCR 引擎")
    }

    override fun warmUp() {
        val ready = engines.firstOrNull {
            runCatching { it.readiness().ready }.getOrDefault(false)
        } ?: return
        runCatching { ready.warmUp() }
    }

    override fun recognize(bitmap: Bitmap, callback: (Result<List<ImeOcrBlock>>) -> Unit) {
        val ready = engines.firstOrNull {
            runCatching { it.readiness().ready }.getOrDefault(false)
        }
        if (ready == null) {
            val message = when (val block = readiness()) {
                is ImeOcrReadiness.NeedsModel -> block.message
                is ImeOcrReadiness.NeedsPermission -> block.message
                is ImeOcrReadiness.Unavailable -> block.message
                ImeOcrReadiness.Ready -> "识别引擎不可用"
            }
            callback(Result.failure(IllegalStateException(message)))
            return
        }
        ready.recognize(bitmap, callback)
    }
}
