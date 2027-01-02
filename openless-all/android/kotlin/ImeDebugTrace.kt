package com.openless.app

import android.content.Context
import android.text.InputType
import android.view.inputmethod.EditorInfo
import java.io.File
import java.io.FileOutputStream
import java.io.IOException
import java.util.ArrayDeque
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicLong
import java.util.concurrent.locks.ReentrantLock
import kotlin.concurrent.withLock

/**
 * Debug-build-only diagnostic trace for the keyboard candidate pipeline.
 *
 * Privacy is enforced by this API rather than by discipline at the call sites:
 *  - The only free strings ever written are the validated lowercase pinyin spelling and
 *    its complete syllable split (`[a-z']` and spaces only, bounded length) recorded by
 *    [pinyinSegment]. They are the user's input code, never editor body text, cursor
 *    context, candidate labels or committed output.
 *  - Everything else written is an enum name declared in this file plus numbers. Candidate
 *    labels are accepted only to count code points; they are never retained or hashed.
 *  - The host package name and the scene label are reduced to small classification
 *    codes. Neither the original string nor a hash of it is recorded.
 *  - Sampling arms only for an ordinary text field that already allows personalized
 *    learning ([ImeLearningPolicy], [ImePrivacyPolicy]). A password variation, a
 *    non-text class, [EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING], or a sensitive
 *    editor package disarms sampling until the next eligible field.
 *
 * Storage is bounded, rolling and private: `noBackupFilesDir/ime-debug-trace/trace.log`
 * plus `.1` .. `.{MAX_FILES-1}` (each at most [MAX_BYTES]). The no-backup directory is
 * excluded from Android Auto Backup by the platform, and nothing is ever uploaded or
 * sent to a remote host. Records are queued and written by one daemon thread
 * ([THREAD_NAME]); with [MAX_PENDING] lines already queued the newest record is dropped
 * instead of blocking the IME. The trace is off in release builds regardless of the
 * caller's request ([allowsTrace]).
 */
internal object ImeDebugTrace {
    /** Bumped whenever the line shape or field set changes. Also the first line token. */
    const val SCHEMA = 1
    const val DIRECTORY = "ime-debug-trace"
    const val FILE_NAME = "trace.log"
    const val MAX_BYTES = 128 * 1024
    const val MAX_FILES = 4
    const val MAX_PENDING = 64
    /** Longest pinyin spelling accepted by [pinyinSegment]; longer drafts are not recorded. */
    const val MAX_SPELLING_CHARS = 64
    const val THREAD_NAME = "openless-ime-trace"
    const val FLUSH_TIMEOUT_MS = 1_000L
    const val CLOSE_TIMEOUT_MS = 1_000L

    enum class Event(val fields: Set<Field>) {
        SESSION(setOf(Field.SCHEMA)),
        FIELD(setOf(
            Field.INPUT_CLASS, Field.INPUT_VARIATION, Field.LEARNING_ALLOWED, Field.PASSWORD,
            Field.NO_PERSONALIZED_LEARNING, Field.SENSITIVE_PACKAGE, Field.ORDINARY_FIELD,
            Field.SCENE, Field.ELIGIBLE,
        )),
        PINYIN_MENU(setOf(
            Field.COMPOSITION_CHARS, Field.CANDIDATE_ROWS, Field.DISTINCT_ROWS, Field.MULTI_CHAR_ROWS,
            Field.MAX_ROW_CHARS, Field.SOURCE_LOCAL, Field.SOURCE_CLOUD, Field.SOURCE_CORRECTION,
            Field.SOURCE_PREDICTION, Field.SOURCE_ACTOR, Field.SOURCE_OTHER, Field.HAS_NEXT,
            Field.ELAPSED_MS,
        )),
        PINYIN_SEGMENT(setOf(
            Field.INPUT_CHARS, Field.SPELLING, Field.DISPLAY_SYLLABLES, Field.ENGINE_SYLLABLES,
            Field.SYLLABLE_COUNT, Field.COMPLETE, Field.ELAPSED_MS,
        )),
        CANDIDATE_CONSUME(setOf(
            Field.INPUT_CHARS, Field.CANDIDATE_ROWS, Field.CONSUME_FULL, Field.CONSUME_PARTIAL,
            Field.CONSUME_MISSING, Field.CONSUME_MIN, Field.CONSUME_MAX,
        )),
        CANDIDATE_PICK(setOf(
            Field.ROW, Field.SOURCE_CLASS, Field.CANDIDATE_ROWS, Field.PAGE, Field.CONSUMED,
        )),
    }

    enum class Field {
        SCHEMA,
        INPUT_CLASS, INPUT_VARIATION, LEARNING_ALLOWED, PASSWORD, NO_PERSONALIZED_LEARNING,
        SENSITIVE_PACKAGE, ORDINARY_FIELD, SCENE, ELIGIBLE,
        COMPOSITION_CHARS, CANDIDATE_ROWS, DISTINCT_ROWS, MULTI_CHAR_ROWS, MAX_ROW_CHARS,
        SOURCE_LOCAL, SOURCE_CLOUD, SOURCE_CORRECTION, SOURCE_PREDICTION, SOURCE_ACTOR, SOURCE_OTHER,
        HAS_NEXT, ELAPSED_MS,
        SPELLING, DISPLAY_SYLLABLES, ENGINE_SYLLABLES, SYLLABLE_COUNT, COMPLETE, INPUT_CHARS,
        CONSUME_FULL, CONSUME_PARTIAL, CONSUME_MISSING, CONSUME_MIN, CONSUME_MAX,
        ROW, SOURCE_CLASS, PAGE, CONSUMED,
    }

    @Volatile private var core: ImeDebugTraceCore? = null

    /** Debug builds require an explicit opt-in; release builds can never enable the trace. */
    fun allowsTrace(requested: Boolean = false, debugBuild: Boolean = BuildConfig.DEBUG): Boolean =
        requested && debugBuild

    /**
     * True only for an ordinary text field that already permits learning. Mirrors the
     * IME service's own `normalField` gate and additionally refuses packages that
     * [ImePrivacyPolicy] marks sensitive. Never reads editor content.
     */
    fun samplesField(inputType: Int, imeOptions: Int, packageName: String?): Boolean {
        val ordinary = (inputType and InputType.TYPE_MASK_CLASS) == InputType.TYPE_CLASS_TEXT
        return ordinary && ImeLearningPolicy.allowsLearning(inputType, imeOptions) &&
            !ImeEditorFieldPolicy.prefersNumeric(inputType) &&
            !ImePrivacyPolicy.isSensitivePackage(packageName)
    }

    /**
     * Only a debug caller passing requested=true can start a trace.
     * Do not persist typed spellings merely because the app is debuggable.
     */
    @Synchronized
    fun install(context: Context, requested: Boolean = false): Boolean {
        core?.close()
        core = null
        if (!allowsTrace(requested, BuildConfig.DEBUG)) return false
        val next = ImeDebugTraceCore(ImeDebugTraceStore(
            directory = File(context.applicationContext.noBackupFilesDir, DIRECTORY),
            maxBytes = MAX_BYTES,
            maxFiles = MAX_FILES,
            maxPending = MAX_PENDING,
            fileName = FILE_NAME,
            threadName = THREAD_NAME,
        ))
        core = next
        next.record(Event.SESSION, mapOf(Field.SCHEMA to SCHEMA.toLong()))
        return true
    }

    /** Drain and close the writer; a later [install] starts a fresh trace. */
    @Synchronized
    fun stop() {
        core?.close()
        core = null
    }

    val isEnabled: Boolean get() = core != null
    val isSampling: Boolean get() = core?.isSampling == true

    /** Private no-backup directory the rolling files live in; no public or external storage. */
    fun directory(context: Context): File =
        File(context.applicationContext.noBackupFilesDir, DIRECTORY)

    /**
     * Classify a host field and arm/disarm sampling. Call on every `onStartInput` and
     * optionally with `(0, 0, null)` when the input view goes away. Pass
     * [ImeHostScene.classify]'s result as [scene] to record its code without the label.
     */
    fun hostField(inputType: Int, imeOptions: Int, packageName: String?, scene: String? = null): Boolean =
        core?.hostField(inputType, imeOptions, packageName, scene) ?: false

    /**
     * Record one displayed pinyin menu. [composition] and [rows] are read for code point
     * counts only. [sources] is the per-row [ImeCandidateIdentity.source] list; only when
     * it lines up with [rows] one row per entry are source buckets recorded. No label,
     * source string or committed text reaches the file.
     */
    fun pinyinMenu(
        composition: CharSequence?,
        rows: List<CharSequence>,
        hasNext: Boolean,
        sources: List<String> = emptyList(),
        elapsedMs: Long = 0L,
    ): Boolean = core?.pinyinMenu(composition, rows, hasNext, sources, elapsedMs) ?: false

    /**
     * Record the complete pinyin segmentation for an ordinary learning field. [raw] is the
     * typed spelling (`a-z`, `'`, at most [MAX_SPELLING_CHARS]); only this bounded input code
     * is written, never editor text or context. [enginePreedit] supplies the engine's own
     * preedit so its segment tail can be compared with the locally displayed segmentation.
     */
    fun pinyinSegment(raw: String?, enginePreedit: String? = null): Boolean =
        core?.pinyinSegment(raw, enginePreedit) ?: false

    /**
     * Record how displayed candidates consume the typed pinyin. [consumeEnds] is the
     * [JSONObject] `consume_end` sentinel list (-1/0 when a row has none); only counts are
     * stored, never candidate text.
     */
    fun candidateConsumption(inputChars: Int, consumeEnds: List<Int>): Boolean =
        core?.candidateConsumption(inputChars, consumeEnds) ?: false

    /** Record a candidate tap without the tapped text: row, source class, count, page, consumed. */
    fun candidatePick(
        row: Int,
        source: String?,
        candidateRows: Int,
        page: Int = 0,
        consumeEnd: Int = -1,
    ): Boolean = core?.candidatePick(row, source, candidateRows, page, consumeEnd) ?: false

    /** Numeric-only event for future diagnostics; fields outside [Event.fields] are dropped. */
    fun record(event: Event, values: Map<Field, Long>): Boolean = core?.record(event, values) ?: false

    fun flush(timeoutMs: Long = FLUSH_TIMEOUT_MS): Boolean = core?.flush(timeoutMs) ?: false
}

private enum class TraceSource { LOCAL, CLOUD, CORRECTION, PREDICTION, ACTOR, OTHER }

private fun traceSource(source: String?): TraceSource = when {
    source == "rime-local" -> TraceSource.LOCAL
    source == "rime-cloud" -> TraceSource.CLOUD
    source == "rime-correction" -> TraceSource.CORRECTION
    source == "rime-prediction" -> TraceSource.PREDICTION
    source != null && source.startsWith("actor:") -> TraceSource.ACTOR
    else -> TraceSource.OTHER
}

private fun traceScene(scene: String?): Int = when (scene) {
    "chat" -> 1
    "address" -> 2
    "search" -> 3
    "email" -> 4
    "uri" -> 5
    else -> 0
}

/** Only lowercase pinyin letters, apostrophes and (for splits) spaces may reach the file. */
private fun pinyinText(value: String, limit: Int, allowSpace: Boolean): String? {
    if (value.isEmpty() || value.length > limit) return null
    for (c in value) {
        if (c in 'a'..'z' || c == '\'') continue
        if (allowSpace && c == ' ') continue
        return null
    }
    return value
}

/** Keep only the pinyin tail of the engine's preedit and normalize its separators. */
private fun engineSyllables(preedit: String?): String? {
    if (preedit.isNullOrBlank()) return null
    val tail = preedit.drop(ImeChineseCandidateOrder.prefixEnd(preedit))
    return tail.trim().replace(Regex("[ '’]+"), " ").trim().ifEmpty { null }
}

/**
 * Testable core holding the sampling state. A null [store] is the disabled state, so
 * none of the sample helpers can record without an installed trace.
 */
internal class ImeDebugTraceCore(
    private val store: ImeDebugTraceStore? = null,
    private val now: () -> Long = System::currentTimeMillis,
) {
    @Volatile var isSampling: Boolean = false
        private set

    val isEnabled: Boolean get() = store != null

    fun hostField(inputType: Int, imeOptions: Int, packageName: String?, scene: String? = null): Boolean {
        val active = store
        if (active == null) {
            isSampling = false
            return false
        }
        val inputClass = inputType and InputType.TYPE_MASK_CLASS
        val inputVariation = inputType and InputType.TYPE_MASK_VARIATION
        val learning = ImeLearningPolicy.allowsLearning(inputType, imeOptions)
        val password = ImeLearningPolicy.isPassword(inputType)
        val noPersonalized = imeOptions and EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING != 0
        val sensitive = ImePrivacyPolicy.isSensitivePackage(packageName)
        val ordinary = inputClass == InputType.TYPE_CLASS_TEXT
        val eligible = ImeDebugTrace.samplesField(inputType, imeOptions, packageName)
        isSampling = eligible
        active.offer(line(ImeDebugTrace.Event.FIELD, mapOf(
            ImeDebugTrace.Field.INPUT_CLASS to inputClass.toLong(),
            ImeDebugTrace.Field.INPUT_VARIATION to inputVariation.toLong(),
            ImeDebugTrace.Field.LEARNING_ALLOWED to learning.asTraceFlag(),
            ImeDebugTrace.Field.PASSWORD to password.asTraceFlag(),
            ImeDebugTrace.Field.NO_PERSONALIZED_LEARNING to noPersonalized.asTraceFlag(),
            ImeDebugTrace.Field.SENSITIVE_PACKAGE to sensitive.asTraceFlag(),
            ImeDebugTrace.Field.ORDINARY_FIELD to ordinary.asTraceFlag(),
            ImeDebugTrace.Field.SCENE to traceScene(scene).toLong(),
            ImeDebugTrace.Field.ELIGIBLE to eligible.asTraceFlag(),
        ), now()))
        return eligible
    }

    fun pinyinMenu(
        composition: CharSequence?,
        rows: List<CharSequence>,
        hasNext: Boolean,
        sources: List<String> = emptyList(),
        elapsedMs: Long = 0L,
    ): Boolean {
        val active = store ?: return false
        if (!isSampling) return false
        var distinct = 0
        var multiChar = 0
        var maxChars = 0
        val seen = HashSet<String>(rows.size)
        for (row in rows) {
            val chars = Character.codePointCount(row, 0, row.length)
            if (chars > 1) multiChar++
            if (chars > maxChars) maxChars = chars
            if (seen.add(row.toString())) distinct++
        }
        val values = HashMap<ImeDebugTrace.Field, Long>()
        values[ImeDebugTrace.Field.COMPOSITION_CHARS] =
            (composition?.let { Character.codePointCount(it, 0, it.length) } ?: 0).toLong()
        values[ImeDebugTrace.Field.CANDIDATE_ROWS] = rows.size.toLong()
        values[ImeDebugTrace.Field.DISTINCT_ROWS] = distinct.toLong()
        values[ImeDebugTrace.Field.MULTI_CHAR_ROWS] = multiChar.toLong()
        values[ImeDebugTrace.Field.MAX_ROW_CHARS] = maxChars.toLong()
        values[ImeDebugTrace.Field.HAS_NEXT] = hasNext.asTraceFlag()
        values[ImeDebugTrace.Field.ELAPSED_MS] = elapsedMs.coerceAtLeast(0L)
        if (sources.size == rows.size) {
            val counts = IntArray(TraceSource.entries.size)
            for (source in sources) counts[traceSource(source).ordinal]++
            values[ImeDebugTrace.Field.SOURCE_LOCAL] = counts[TraceSource.LOCAL.ordinal].toLong()
            values[ImeDebugTrace.Field.SOURCE_CLOUD] = counts[TraceSource.CLOUD.ordinal].toLong()
            values[ImeDebugTrace.Field.SOURCE_CORRECTION] = counts[TraceSource.CORRECTION.ordinal].toLong()
            values[ImeDebugTrace.Field.SOURCE_PREDICTION] = counts[TraceSource.PREDICTION.ordinal].toLong()
            values[ImeDebugTrace.Field.SOURCE_ACTOR] = counts[TraceSource.ACTOR.ordinal].toLong()
            values[ImeDebugTrace.Field.SOURCE_OTHER] = counts[TraceSource.OTHER.ordinal].toLong()
        }
        return active.offer(line(ImeDebugTrace.Event.PINYIN_MENU, values, now()))
    }

    fun pinyinSegment(raw: String?, enginePreedit: String? = null): Boolean {
        val active = store ?: return false
        if (!isSampling) return false
        val spelling = raw?.let {
            pinyinText(it, ImeDebugTrace.MAX_SPELLING_CHARS, allowSpace = false)
        } ?: return false
        val display = spelling.split('\'').filter { it.isNotEmpty() }
            .joinToString(" ") { if (it.length < 2) it else pinyinDisplaySegments(it) }
            .let { pinyinText(it, ImeDebugTrace.MAX_SPELLING_CHARS, allowSpace = true) }
            ?: return false
        val units = display.split(' ').filter { it.isNotEmpty() }
        if (units.isEmpty()) return false
        val engine = engineSyllables(enginePreedit)
            ?.let { pinyinText(it, ImeDebugTrace.MAX_SPELLING_CHARS, allowSpace = true) }
        val values = HashMap<ImeDebugTrace.Field, Long>()
        values[ImeDebugTrace.Field.INPUT_CHARS] = spelling.length.toLong()
        values[ImeDebugTrace.Field.SYLLABLE_COUNT] = units.size.toLong()
        values[ImeDebugTrace.Field.COMPLETE] = units.all(ImePinyinPrior::complete).asTraceFlag()
        val text = HashMap<ImeDebugTrace.Field, String>()
        text[ImeDebugTrace.Field.SPELLING] = spelling
        text[ImeDebugTrace.Field.DISPLAY_SYLLABLES] = display
        if (engine != null) text[ImeDebugTrace.Field.ENGINE_SYLLABLES] = engine
        return active.offer(line(ImeDebugTrace.Event.PINYIN_SEGMENT, values, now(), text))
    }

    /**
     * Summarize candidate `consume_end` values: a row consumes the whole input, only a
     * prefix, or nothing trustworthy. Counts only; no row text is accepted.
     */
    fun candidateConsumption(inputChars: Int, consumeEnds: List<Int>): Boolean {
        val active = store ?: return false
        if (!isSampling || inputChars <= 0 || consumeEnds.isEmpty()) return false
        var full = 0
        var partial = 0
        var missing = 0
        var min = Int.MAX_VALUE
        var max = Int.MIN_VALUE
        for (end in consumeEnds) {
            when {
                end == inputChars -> full++
                end in 1 until inputChars -> partial++
                else -> missing++
            }
            if (end in 1..inputChars) {
                if (end < min) min = end
                if (end > max) max = end
            }
        }
        return active.offer(line(ImeDebugTrace.Event.CANDIDATE_CONSUME, mapOf(
            ImeDebugTrace.Field.INPUT_CHARS to inputChars.toLong(),
            ImeDebugTrace.Field.CANDIDATE_ROWS to consumeEnds.size.toLong(),
            ImeDebugTrace.Field.CONSUME_FULL to full.toLong(),
            ImeDebugTrace.Field.CONSUME_PARTIAL to partial.toLong(),
            ImeDebugTrace.Field.CONSUME_MISSING to missing.toLong(),
            ImeDebugTrace.Field.CONSUME_MIN to (if (min == Int.MAX_VALUE) 0 else min).toLong(),
            ImeDebugTrace.Field.CONSUME_MAX to (if (max == Int.MIN_VALUE) 0 else max).toLong(),
        ), now()))
    }

    fun candidatePick(
        row: Int,
        source: String?,
        candidateRows: Int,
        page: Int = 0,
        consumeEnd: Int = -1,
    ): Boolean {
        val active = store ?: return false
        if (!isSampling) return false
        return active.offer(line(ImeDebugTrace.Event.CANDIDATE_PICK, mapOf(
            ImeDebugTrace.Field.ROW to row.toLong(),
            ImeDebugTrace.Field.SOURCE_CLASS to (traceSource(source).ordinal + 1).toLong(),
            ImeDebugTrace.Field.CANDIDATE_ROWS to candidateRows.toLong(),
            ImeDebugTrace.Field.PAGE to page.toLong(),
            ImeDebugTrace.Field.CONSUMED to consumeEnd.toLong(),
        ), now()))
    }

    fun record(event: ImeDebugTrace.Event, values: Map<ImeDebugTrace.Field, Long>): Boolean {
        val active = store ?: return false
        return active.offer(line(event, values, now()))
    }

    fun flush(timeoutMs: Long = ImeDebugTrace.FLUSH_TIMEOUT_MS): Boolean =
        store?.flush(timeoutMs) ?: false

    fun close() {
        store?.close()
    }

    /**
     * One line per record: `SCHEMA|epochMillis|EVENT|FIELD=long...`. Only the fields
     * declared by the event's own schema are emitted, in [ImeDebugTrace.Field] order;
     * any value keyed to a field this event does not own is silently left out.
     */
    private fun line(
        event: ImeDebugTrace.Event,
        values: Map<ImeDebugTrace.Field, Long>,
        timeMs: Long,
        text: Map<ImeDebugTrace.Field, String> = emptyMap(),
    ): String = buildString(160) {
        append(ImeDebugTrace.SCHEMA).append('|').append(timeMs).append('|').append(event.name)
        for (field in ImeDebugTrace.Field.entries) {
            if (field !in event.fields) continue
            val value = values[field]
            val token = text[field]
            if (value == null && token == null) continue
            append('|').append(field.name).append('=')
            if (value != null) append(value) else append(token)
        }
    }
}

private fun Boolean.asTraceFlag(): Long = if (this) 1L else 0L

/**
 * Bounded rolling file sink. [offer] only enqueues (never touches the disk); one daemon
 * thread appends and rotates the file set. Queue overflow drops the newest line and is
 * counted instead of slowing the caller. [beforeWrite] is an observability/test hook run
 * on the writer thread before each append; production callers leave it null.
 */
internal class ImeDebugTraceStore(
    private val directory: File,
    private val maxBytes: Int,
    private val maxFiles: Int,
    private val maxPending: Int,
    private val fileName: String = ImeDebugTrace.FILE_NAME,
    private val threadName: String = ImeDebugTrace.THREAD_NAME,
    private val beforeWrite: (() -> Unit)? = null,
) {
    init {
        require(maxBytes > 0) { "maxBytes must be positive" }
        require(maxFiles > 0) { "maxFiles must be positive" }
        require(maxPending > 0) { "maxPending must be positive" }
    }

    private val lock = ReentrantLock()
    private val drained = lock.newCondition()
    private val queue = ArrayDeque<String>()
    private var writing = false
    private val closed = AtomicBoolean(false)
    private val acceptedCounter = AtomicLong()
    private val droppedCounter = AtomicLong()
    private val skippedCounter = AtomicLong()
    private val failureCounter = AtomicLong()

    val acceptedCount: Long get() = acceptedCounter.get()
    val droppedCount: Long get() = droppedCounter.get()
    val skippedCount: Long get() = skippedCounter.get()
    val failureCount: Long get() = failureCounter.get()

    private val worker = Thread({ drain() }, threadName).apply {
        isDaemon = true
        start()
    }

    /** Non-blocking enqueue. False when closed or when the bounded queue is full. */
    fun offer(line: String): Boolean {
        if (line.isEmpty()) return false
        lock.withLock {
            if (closed.get()) return false
            if (queue.size >= maxPending) {
                droppedCounter.incrementAndGet()
                return false
            }
            queue.addLast(line)
            drained.signalAll()
        }
        acceptedCounter.incrementAndGet()
        return true
    }

    /** Wait until every accepted line has been written (or [timeoutMs] elapses). */
    fun flush(timeoutMs: Long = ImeDebugTrace.FLUSH_TIMEOUT_MS): Boolean {
        val deadline = System.nanoTime() + TimeUnit.MILLISECONDS.toNanos(timeoutMs.coerceAtLeast(0L))
        lock.withLock {
            while (queue.isNotEmpty() || writing) {
                val remaining = deadline - System.nanoTime()
                if (remaining <= 0L) return false
                try {
                    drained.await(remaining, TimeUnit.NANOSECONDS)
                } catch (error: InterruptedException) {
                    Thread.currentThread().interrupt()
                    return false
                }
            }
            return true
        }
    }

    /** Drain queued lines, then stop the worker. Idempotent. */
    fun close() {
        if (!closed.compareAndSet(false, true)) return
        lock.withLock { drained.signalAll() }
        try {
            worker.join(ImeDebugTrace.CLOSE_TIMEOUT_MS)
        } catch (error: InterruptedException) {
            Thread.currentThread().interrupt()
        }
        if (worker.isAlive) worker.interrupt()
    }

    private fun drain() {
        while (true) {
            val line = try {
                takeLine()
            } catch (error: InterruptedException) {
                return
            }
            if (line == null) return
            try {
                beforeWrite?.invoke()
                append(line)
            } catch (error: Throwable) {
                failureCounter.incrementAndGet()
            } finally {
                lock.withLock {
                    writing = false
                    drained.signalAll()
                }
            }
        }
    }

    private fun takeLine(): String? = lock.withLock {
        while (queue.isEmpty() && !closed.get()) drained.await()
        if (queue.isEmpty()) null else {
            writing = true
            queue.removeFirst()
        }
    }

    private fun append(line: String) {
        val bytes = line.toByteArray(Charsets.UTF_8)
        if (bytes.size + 1 > maxBytes) {
            skippedCounter.incrementAndGet()
            return
        }
        ensureDirectory()
        val current = File(directory, fileName)
        val length = current.length()
        if (length > 0L && length + bytes.size + 1 > maxBytes && !rotate(current)) {
            throw IOException("trace roll failed")
        }
        FileOutputStream(current, true).use { stream ->
            stream.write(bytes)
            stream.write('\n'.code)
        }
    }

    private fun ensureDirectory() {
        if (directory.isDirectory) return
        if (!directory.mkdirs() && !directory.isDirectory) throw IOException("trace directory")
    }

    /** Drop the oldest file, shift the rest down one suffix, then retire the current one. */
    private fun rotate(current: File): Boolean {
        if (maxFiles <= 1) return current.delete() || !current.exists()
        if (!deleteIfPresent(File(directory, "$fileName.${maxFiles - 1}"))) return false
        for (index in maxFiles - 1 downTo 2) {
            val source = File(directory, "$fileName.${index - 1}")
            if (!source.exists()) continue
            val target = File(directory, "$fileName.$index")
            if (!deleteIfPresent(target) || !source.renameTo(target)) return false
        }
        val first = File(directory, "$fileName.1")
        if (!deleteIfPresent(first)) return false
        return current.renameTo(first)
    }

    private fun deleteIfPresent(file: File): Boolean = !file.exists() || file.delete()
}
