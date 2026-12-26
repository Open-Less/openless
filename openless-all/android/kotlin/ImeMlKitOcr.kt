package com.openless.app

import android.content.Context
import android.graphics.Bitmap
import android.graphics.Point
import android.graphics.Rect
import android.util.Log
import com.google.android.gms.tasks.Tasks
import com.google.mlkit.vision.common.InputImage
import com.google.mlkit.vision.text.TextRecognition
import com.google.mlkit.vision.text.chinese.ChineseTextRecognizerOptions
import com.google.mlkit.vision.text.latin.TextRecognizerOptions
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit

/**
 * Offline OCR fallback backed by ML Kit's bundled (on-device) text
 * recognition models: Chinese first, Latin when Chinese finds nothing.
 *
 * Unlike the Play-services variant, `text-recognition-chinese` and
 * `text-recognition` ship their models inside the AAR
 * (`assets/mlkit-google-ocr-models/...`), so recognition works without
 * Google Play services. The dependency is declared in app/build.gradle.kts.
 *
 * Every failure (no GMS core, unavailable recognizer, timeout) degrades to
 * a readable [Result.failure]; creation is lazy and guarded so a missing
 * runtime can never crash the IME. Recognizers are cached for the lifetime
 * of the engine so tapping the shutter after [warmUp] reuses the already
 * loaded models instead of paying a cold start on every capture.
 */
internal class ImeMlKitOcrEngine(
    private val context: Context,
    private val recognizerFactory: (String) -> com.google.mlkit.vision.text.TextRecognizer = { kind ->
        if (kind == KIND_CHINESE) {
            TextRecognition.getClient(ChineseTextRecognizerOptions.Builder().build())
        } else {
            TextRecognition.getClient(TextRecognizerOptions.DEFAULT_OPTIONS)
        }
    },
) : ImeOcrEngine {

    private val executor = Executors.newSingleThreadExecutor { task ->
        Thread(task, "OpenLessMlKitOcr").apply { isDaemon = true }
    }
    private val recognizerLock = Any()
    private var chineseRecognizer: com.google.mlkit.vision.text.TextRecognizer? = null
    private var latinRecognizer: com.google.mlkit.vision.text.TextRecognizer? = null
    private var closed = false

    override fun close() {
        synchronized(recognizerLock) {
            if (closed) return
            closed = true
            runCatching { chineseRecognizer?.close() }
            chineseRecognizer = null
            runCatching { latinRecognizer?.close() }
            latinRecognizer = null
        }
        executor.shutdown()
    }

    /** ML Kit's bundled models need no download, so readiness is pure capability. */
    override fun readiness(): ImeOcrReadiness = try {
        // Touch the entry point: on a build without the runtime this throws
        // NoClassDefFoundError, which we report instead of crashing.
        Class.forName("com.google.mlkit.vision.text.TextRecognition")
        ImeOcrReadiness.Ready
    } catch (error: Throwable) {
        Log.w(TAG, "ML Kit OCR runtime unavailable", error)
        ImeOcrReadiness.Unavailable("本地识别内核不可用：${error.javaClass.simpleName}")
    }

    /**
     * Loads both bundled recognizers and runs one probe through them on the
     * worker thread so the first real capture does not wait for model init.
     */
    override fun warmUp() {
        if (!readiness().ready) return
        runCatching {
            executor.execute {
                runCatching {
                    val probe = Bitmap.createBitmap(32, 32, Bitmap.Config.ARGB_8888)
                    try {
                        val chinese = recognizerFor(KIND_CHINESE)
                        runCatching {
                            Tasks.await(
                                chinese.process(InputImage.fromBitmap(probe, 0)),
                                WARMUP_TIMEOUT_MS, TimeUnit.MILLISECONDS,
                            )
                        }
                        val latin = recognizerFor(KIND_LATIN)
                        runCatching {
                            Tasks.await(
                                latin.process(InputImage.fromBitmap(probe, 0)),
                                WARMUP_TIMEOUT_MS, TimeUnit.MILLISECONDS,
                            )
                        }
                    } finally {
                        probe.recycle()
                    }
                }
            }
        }
    }

    override fun recognize(bitmap: Bitmap, callback: (Result<List<ImeOcrBlock>>) -> Unit) {
        val readiness = readiness()
        if (!readiness.ready) {
            callback(Result.failure(IllegalStateException(
                (readiness as? ImeOcrReadiness.Unavailable)?.message ?: "本地识别不可用")))
            return
        }
        executor.execute {
            val result = runCatching {
                val chinese = recognizeWith(bitmap, KIND_CHINESE)
                if (chinese.isNotEmpty()) chinese else recognizeWith(bitmap, KIND_LATIN)
            }
            callback(result)
        }
    }

    private fun recognizerFor(kind: String): com.google.mlkit.vision.text.TextRecognizer =
        synchronized(recognizerLock) {
            if (closed) error("识别器已释放")
            if (kind == KIND_CHINESE) {
                chineseRecognizer ?: recognizerFactory(kind).also { chineseRecognizer = it }
            } else {
                latinRecognizer ?: recognizerFactory(kind).also { latinRecognizer = it }
            }
        }

    private fun recognizeWith(bitmap: Bitmap, kind: String): List<ImeOcrBlock> {
        val recognizer = recognizerFor(kind)
        val image = InputImage.fromBitmap(bitmap, 0)
        val text = Tasks.await(recognizer.process(image), TIMEOUT_MS, TimeUnit.MILLISECONDS)
            ?: error("ML Kit 未返回识别结果")
        return text.textBlocks.flatMap { block ->
            val lines = block.lines.ifEmpty { listOf<com.google.mlkit.vision.text.Text.Line>() }
            if (lines.isEmpty()) {
                val bounds = block.boundingBox
                listOfNotNull(blockOf(block.text, bounds, block.cornerPoints))
            } else {
                lines.mapNotNull { line ->
                    val bounds: Rect? = line.boundingBox
                    blockOf(line.text, bounds, runCatching { line.cornerPoints }.getOrNull())
                }
            }
        }
    }

    /**
     * Converts one ML Kit line/block into an [ImeOcrBlock], preserving its four
     * clock-wise corner points as a tilted [ImeOcrQuad]. Falls back to the
     * axis-aligned bounding box when corner points are absent or degenerate.
     */
    private fun blockOf(text: String, bounds: Rect?, corners: Array<Point>?): ImeOcrBlock? {
        val value = text.trim().takeIf { it.isNotBlank() } ?: return null
        val quad = corners?.let { points ->
            if (points.size == 4) {
                ImeOcrQuad.fromPoints(points.map { ImeOcrPoint(it.x.toFloat(), it.y.toFloat()) })
            } else null
        }
        if (quad != null) {
            return ImeOcrBlock(value, quad.left, quad.top, quad.right, quad.bottom, quad)
        }
        if (bounds != null) {
            return ImeOcrBlock(
                value,
                bounds.left.toFloat(), bounds.top.toFloat(),
                bounds.right.toFloat(), bounds.bottom.toFloat(),
            )
        }
        return ImeOcrBlock(value)
    }

    companion object {
        const val KIND_CHINESE = "chinese"
        const val KIND_LATIN = "latin"
        const val TIMEOUT_MS = 30_000L
        const val WARMUP_TIMEOUT_MS = 8_000L
        private const val TAG = "ImeMlKitOcr"
    }
}
