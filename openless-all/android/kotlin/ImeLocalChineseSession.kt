package com.openless.app

import android.content.Context
import android.os.Handler
import android.os.Looper
import java.util.concurrent.Executors

/** Local-only picker modes. All editor operations stay on main; workers only see codes/ink. */
internal class ImeLocalChineseSession(
    context: Context,
    private val active: () -> String?,
    private val panel: () -> ImeTypingPanel?,
    private val dictionary: (String) -> java.io.InputStream = { context.applicationContext.assets.open(it) },
    private val worker: java.util.concurrent.ExecutorService = Executors.newSingleThreadExecutor(),
    private val autoWrite: ((String) -> ((String) -> Unit)?)? = null,
    private val onUnhandled: (ImeKeyAction) -> Unit = {},
    private val commit: (String) -> ImePendingWrite.Outcome,
) {
    private val app = context.applicationContext
    private val main = Handler(Looper.getMainLooper())
    private var index: Pair<String, ImeChineseIndex>? = null
    @Volatile private var generation = 0L
    private var code = ""
    private var words = emptyList<String>()
    private var spelling: String? = null
    private var pending = false
    private var uncertain = false
    private var rejected = false
    private val deferred = ArrayDeque<ImeKeyAction>()
    val rawPinyin get() = if (active() in setOf("double", "pinyin9")) code else ""
    val composing get() = code.isNotEmpty() || strokes.isNotEmpty()
    private var strokes = emptyList<List<Pair<Float, Float>>>()

    private var correction: ((String) -> Unit)? = null
    private fun finishCorrection() {
        if (correction == null) return
        correction = null
        generation++
        words = emptyList()
        render()
    }
    fun close() { reset(); worker.shutdownNow() }
    private var editorEpoch = 0L
    fun reset() {
        editorEpoch++
        resetDraft()
    }
    private fun resetDraft() {
        generation++
        uncertain = false
        rejected = false
        correction = null
        code = ""; spelling = null; words = emptyList(); strokes = emptyList(); pending = false; deferred.clear()
        panel()?.resetLocalInk()
    }
    fun clear() { reset(); render() }
    fun render(error: String? = null) {
        val mode = active() ?: return
        val ticket = generation
        panel()?.apply {
            showLocalChinese(mode, strokes, ::finishCorrection, ::ink)
            setCandidatePagination(null)
            val annotate = mode == "handwriting" && ImeInkOptions.read(app.getSharedPreferences("openless_ime_ui", Context.MODE_PRIVATE)).pinyin
            submitCandidates(words.map { text -> ImeTypingPanel.Candidate(if (annotate) ImeInkReader.label(text) else text, {
                if (generation == ticket && active() == mode &&
                    (mode != "handwriting" || acceptsLocalInk(strokes))) {
                    val replace = correction
                    if (replace == null) choose(text) else {
                        val first = words.firstOrNull()
                        finishCorrection()
                        if (text != first) replace(text)
                    }
                }
            }) }, code.ifEmpty { null }, error ?: mode, composition = ticket, displayFrame = true, formatted = spelling)
        }
    }
    private fun choose(text: String): Boolean {
        if (uncertain) return false
        val ticket = generation
        val mode = active()
        val outcome = commit(text)
        if (ticket != generation || active() != mode) return false
        if (outcome == ImePendingWrite.Outcome.APPLIED) {
            val remaining = deferred.toList()
            val epoch = editorEpoch
            resetDraft()
            render()
            if (editorEpoch != epoch || active() != mode) return false
            replay(remaining)
            return true
        }
        rejected = true
        uncertain = outcome == ImePendingWrite.Outcome.UNKNOWN
        render(if (uncertain) "上屏未确认，请核对输入框后清空草稿" else "未上屏，请重试")
        return false
    }

    private fun replay(actions: List<ImeKeyAction>) {
        val epoch = editorEpoch
        val mode = active()
        for (action in actions) {
            if (epoch != editorEpoch || active() != mode) return
            if (rejected) deferred.addLast(action)
            else if (!handle(action) && epoch == editorEpoch && active() == mode) onUnhandled(action)
        }
    }
    private fun query(mode: String, decode: () -> ImeChineseIndex.Result) {
        val ticket = ++generation
        // Keep the previous candidate rows on screen until the worker returns
        // the new menu; the old synchronous render() here cleared words to an
        // empty list on every key, blanking the candidate strip before the
        // decode arrived (flicker). Stale rows stay inert: their callbacks
        // captured the previous ticket and generation != ticket now.
        spelling = null; pending = true
        worker.execute {
            if (ticket != generation) return@execute
            val result = runCatching(decode)
            main.post {
                if (ticket != generation || active() != mode) return@post
                pending = false
                // Preserve the index's exact-before-completion and frequency order.
                // The spelling, first visible row and Space/Enter must agree.
                words = result.getOrNull()?.words.orEmpty()
                spelling = result.getOrNull()?.spelling?.takeIf { it.isNotBlank() }
                if (mode == "handwriting" && words.isNotEmpty()) {
                    val surface = panel() ?: return@post
                    if (!surface.acceptsLocalInk(strokes)) return@post
                    surface.scheduleLocalInkCommit {
                        if (ticket != generation || active() != mode || panel() !== surface ||
                            !surface.acceptsLocalInk(strokes)) return@scheduleLocalInkCommit
                        val first = words.firstOrNull() ?: return@scheduleLocalInkCommit
                        val replace = if (autoWrite != null) autoWrite.invoke(first) else {
                            commit(first)
                            null
                        }
                        if (ticket != generation || active() != mode) return@scheduleLocalInkCommit
                        correction = replace
                        if (replace == null) words = emptyList()
                        strokes = emptyList()
                        surface.resetLocalInk()
                        render()
                    }
                }
                // A local nine-key draft that decoded to no words must still
                // offer Han (longest matching prefix), never collapse to the
                // raw digit string alone.
                if (mode == "pinyin9" && words.isEmpty() && code.isNotEmpty()) {
                    val fallback = localT9Fallback(code)
                    words = fallback.words
                    // Backfill the pinyin label from the longest decoded
                    // prefix instead of leaving the raw digit string as
                    // the only annotation of a Han fallback.
                    if (spelling.isNullOrBlank()) spelling = fallback.spelling?.takeIf { it.isNotBlank() }
                }
                render(if (result.isFailure) "本地词典或模板不可用" else null)
                val actions = deferred.toList()
                deferred.clear()
                // A failed lookup still has a draft. Replay in order using the
                // same raw-code fallback as a boundary pressed after failure.
                replay(actions)
            }
        }
    }
    private data class T9Fallback(val words: List<String>, val spelling: String?)

    private fun localT9PrefixWords(code: String): List<String> = localT9Fallback(code).words

    /**
     * Longest-prefix Han fallback for a nine-key code with no exact word.
     * Tries progressively shorter prefixes (down to 2 digits) and carries
     * the decoded pinyin spelling of the winning prefix back with the
     * words, retaining the same dictionary order as a normal local menu.
     */
    private fun localT9Fallback(code: String): T9Fallback {
        val digits = code.replace("'", "")
        if (digits.isEmpty() || digits.any { it !in '0'..'9' }) return T9Fallback(emptyList(), null)
        val book = index?.takeIf { it.first == "pinyin9" }?.second ?: return T9Fallback(emptyList(), null)
        // Only pure Han may replace a digit draft. Filtering preserves index order.
        fun hanWords(result: ImeChineseIndex.Result) =
            result.words.filter { ImeChineseCandidateOrder.isChineseCandidate(it) }
        val exact = book.decode(digits)
        hanWords(exact).takeIf { it.isNotEmpty() }?.let { words ->
            return T9Fallback(words, exact.spelling)
        }
        for (end in digits.length - 1 downTo 2) {
            val prefix = digits.take(end)
            if (prefix.any { it !in '2'..'9' }) continue
            val decoded = book.decode(prefix)
            val words = hanWords(decoded)
            if (words.isNotEmpty())
                return T9Fallback(words, decoded.spelling)
        }
        return T9Fallback(emptyList(), null)
    }
    private fun ink(value: List<List<Pair<Float, Float>>>) {
        if (active() != "handwriting") return
        if (value.isEmpty()) { clear(); return }
        strokes = value
        query("handwriting") { ImeChineseIndex.Result(ImeInkReader.recognize(app, value).map { it.text }, null) }
    }
    fun handle(action: ImeKeyAction): Boolean {
        val mode = active() ?: return false
        if (uncertain) return action is ImeKeyAction.Text || action == ImeKeyAction.Space ||
            action == ImeKeyAction.Enter || action == ImeKeyAction.Backspace
        rejected = false
        finishCorrection()
        val fullWubi = mode == "wubi" && code.length == 4
        val boundary = action is ImeKeyAction.Text && (fullWubi || action.literalDecimal ||
            (action.value.singleOrNull()?.isLetterOrDigit() != true && action.value != "'"))
        if (pending && (boundary || action == ImeKeyAction.Space || action == ImeKeyAction.Enter ||
                (deferred.isNotEmpty() && (action is ImeKeyAction.Text || action == ImeKeyAction.Backspace)))) {
            if (deferred.size < 64) deferred.addLast(action)
            return true
        }
        when (action) {
            ImeKeyAction.Space -> {
                choose(words.firstOrNull() ?: code.ifEmpty { " " })
                return true
            }
            ImeKeyAction.Enter -> {
                if (code.isEmpty() && strokes.isEmpty()) return false
                // Ordinary nine-key Enter takes the first Han candidate (local
                // prefix fallback when the exact code has no word) instead of
                // committing the raw digit string as a substitute for Chinese.
                val first = words.firstOrNull()
                    ?: if (mode == "pinyin9" && code.isNotEmpty()) localT9PrefixWords(code).firstOrNull() else null
                (first ?: code.takeIf { it.isNotEmpty() })?.let(::choose)
                return true
            }
            ImeKeyAction.Backspace -> {
                if (code.isEmpty()) return false
                code = code.dropLast(1)
            }
            is ImeKeyAction.Text -> {
                val key = action.value.lowercase()
                // Active literal digits (T9 hold/swipe-up, space-key 0) are pure
                // digits: flush any pending nine-key code as digits + the new
                // digit, never prepend the Han candidate. Normal T9 taps stay
                // Han code entries.
                if (action.literalDecimal && mode == "pinyin9" && action.value.singleOrNull() in '0'..'9') {
                    choose(code + action.value); return true
                }
                val valid = !action.literalDecimal && when (mode) {
                    "pinyin9" -> key.singleOrNull() in '2'..'9' || key == "'"
                    "double", "wubi" -> key.singleOrNull() in 'a'..'z' || (mode == "double" && key == "'")
                    else -> false
                }
                if (!valid) { choose((words.firstOrNull() ?: code) + action.value); return true }
                if (key == "'" && (code.isEmpty() || code.endsWith(key))) return true
                if (fullWubi && !choose(words.firstOrNull() ?: code)) {
                    if (rejected) deferred.addLast(action)
                    return true
                }
                if (code.length >= 64) return true
                code += key
            }
            else -> return false
        }
        val input = code
        if (input.isEmpty()) clear() else query(mode) {
            val book = index?.takeIf { it.first == mode }?.second ?: ImeChineseIndex(mode, dictionary)
                .also { index = mode to it }
            book.decode(input)
        }
        return true
    }
}
