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
    private val commit: (String) -> Unit,
) {
    private val app = context.applicationContext
    private val main = Handler(Looper.getMainLooper())
    private var index: Pair<String, ImeChineseIndex>? = null
    @Volatile private var generation = 0L
    private var code = ""
    private var words = emptyList<String>()
    private var spelling: String? = null
    private var pending = false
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
    fun reset() {
        generation++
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
    private fun choose(text: String) {
        clear()
        commit(text)
    }
    private fun query(mode: String, decode: () -> ImeChineseIndex.Result) {
        val ticket = ++generation
        spelling = null; words = emptyList(); pending = true
        render()
        worker.execute {
            if (ticket != generation) return@execute
            val result = runCatching(decode)
            main.post {
                if (ticket != generation || active() != mode) return@post
                pending = false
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
                    words = localT9PrefixWords(code)
                }
                render(if (result.isFailure) "本地词典或模板不可用" else null)
                val actions = deferred.toList()
                deferred.clear()
                if (result.isSuccess) actions.forEach { handle(it) }
            }
        }
    }
    private fun localT9PrefixWords(code: String): List<String> {
        val digits = code.replace("'", "")
        if (digits.isEmpty() || digits.any { it !in '0'..'9' }) return emptyList()
        val book = index?.takeIf { it.first == "pinyin9" }?.second ?: return emptyList()
        val exact = book.decode(digits).words.filter { it.isNotEmpty() && it.any(::isPinyinHan) }
        if (exact.isNotEmpty()) return exact
        for (end in digits.length - 1 downTo 2) {
            val prefix = digits.take(end)
            if (prefix.any { it !in '2'..'9' }) continue
            val words = book.decode(prefix).words.filter { it.isNotEmpty() && it.any(::isPinyinHan) }
            if (words.isNotEmpty()) return words
        }
        return emptyList()
    }
    private fun ink(value: List<List<Pair<Float, Float>>>) {
        if (active() != "handwriting") return
        if (value.isEmpty()) { clear(); return }
        strokes = value
        query("handwriting") { ImeChineseIndex.Result(ImeInkReader.recognize(app, value).map { it.text }, null) }
    }
    fun handle(action: ImeKeyAction): Boolean {
        val mode = active() ?: return false
        finishCorrection()
        val fullWubi = mode == "wubi" && code.length == 4
        val boundary = action is ImeKeyAction.Text && (fullWubi || action.literalDecimal ||
            (action.value.singleOrNull()?.isLetterOrDigit() != true && action.value != "'"))
        if (pending && (boundary || action == ImeKeyAction.Space || action == ImeKeyAction.Enter ||
                (deferred.isNotEmpty() && action is ImeKeyAction.Text))) {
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
                if (fullWubi) choose(words.firstOrNull() ?: return true)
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
