package com.openless.app

import android.content.Context
import android.graphics.Bitmap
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
 * runtime can never crash the IME.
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

    override fun close() { executor.shutdown() }

    private val executor = Executors.newSingleThreadExecutor { task ->
        Thread(task, "OpenLessMlKitOcr").apply { isDaemon = true }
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

    private fun recognizeWith(bitmap: Bitmap, kind: String): List<ImeOcrBlock> {
        val recognizer = recognizerFactory(kind)
        try {
            val image = InputImage.fromBitmap(bitmap, 0)
            val text = Tasks.await(recognizer.process(image), TIMEOUT_MS, TimeUnit.MILLISECONDS)
                ?: error("ML Kit 未返回识别结果")
            return text.textBlocks.flatMap { block ->
                val lines = block.lines.ifEmpty { listOf<com.google.mlkit.vision.text.Text.Line>() }
                if (lines.isEmpty()) {
                    listOfNotNull(block.text.takeIf { it.isNotBlank() }?.let { line ->
                        val bounds = block.boundingBox
                        ImeOcrBlock(line, bounds?.left?.toFloat() ?: 0f, bounds?.top?.toFloat() ?: 0f,
                            bounds?.right?.toFloat() ?: 0f, bounds?.bottom?.toFloat() ?: 0f)
                    })
                } else {
                    lines.mapNotNull { line ->
                        val value = line.text.takeIf { it.isNotBlank() } ?: return@mapNotNull null
                        val bounds: Rect? = line.boundingBox
                        ImeOcrBlock(value, bounds?.left?.toFloat() ?: 0f, bounds?.top?.toFloat() ?: 0f,
                            bounds?.right?.toFloat() ?: 0f, bounds?.bottom?.toFloat() ?: 0f)
                    }
                }
            }
        } finally {
            runCatching { recognizer.close() }
        }
    }

    companion object {
        const val KIND_CHINESE = "chinese"
        const val KIND_LATIN = "latin"
        const val TIMEOUT_MS = 30_000L
        private const val TAG = "ImeMlKitOcr"
    }
}
