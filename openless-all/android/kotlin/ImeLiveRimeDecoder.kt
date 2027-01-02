package com.openless.app

import android.content.Context
import java.util.concurrent.CompletableFuture
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.Executor
import java.util.concurrent.RejectedExecutionException
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicReference

/** Private, non-learning Rime session, separate from legacy controller. Coalesces to one
 * pending decode; models run on existing Rime domain, never the UI or Core actor thread. */
class ImeLiveRimeDecoder(context: Context, private val pinyin: Boolean = true, private val scheme: String = "full",
    private val initialize: (Context) -> Unit = { OpenLessRime.initialize(it) },
    private val generation: () -> Long = { OpenLessRime.sessionGeneration },
    private val request: (String, String, String) -> org.json.JSONObject = { op, session, arg -> OpenLessRime.request(op, session, arg) },
    override val fullPinyinRecall: Boolean = pinyin && scheme == "full",
    private val executor: Executor = RimeTaskQueue.executor,
    private val allowSavedPhrases: Boolean = false,
    private val toolEditor: Boolean = false,
) : ImeLiveDecoder {
    private val app = context.applicationContext
    private val fuzzyPrefs by lazy { app.getSharedPreferences("openless_ime_ui", Context.MODE_PRIVATE) }
    override fun nativeFuzzyVariants(raw: String): List<String> {
        if (!fullPinyinRecall || raw.length !in 2..6) return emptyList()
        val groups = try { RimeFuzzyPinyin.selected(fuzzyPrefs) } catch (_: ClassCastException) { return emptyList() }
        return RimeFuzzyPinyin.nativeVariants(raw, groups)
    }
    private val phrases by lazy { ImeQuickPhrases(app) }
    override fun rankSaved(raw: String, rows: List<String>) =
        if (allowSavedPhrases && fullPinyinRecall) phrases.rank(raw, rows) else rows
    override fun localTerm(raw: String): String? {
        if (!fullPinyinRecall) return null
        if (allowSavedPhrases) ImeLocalTerms.hitWord(app.imeOptions(), raw)?.let { return it }
        if (raw.length < IdiomLexicon.MIN_CODE_LETTERS || raw.any { it !in 'a'..'z' }) return null
        medicalLexicon.nativeLeader(raw)?.let { return it }
        // The shortest full spelling in the bundled idiom table has seven
        // letters. Short initials must not displace ordinary native phrases.
        if (raw.length < 7) return null
        return idiomLexicon.lookup(raw).singleOrNull()?.takeIf { it.fullPinyin == raw }?.word
    }
    private data class Menu(val raw: String, val preedit: String, val partial: Map<String, String>, val whole: Set<String>, val next: Int?)
    override fun nextOffset(raw: String) = menu?.takeIf { it.raw == raw }?.next
    override fun decodePage(raw: String, offset: Int, single: Boolean): CompletableFuture<ImeDecodedPage> {
        var page: ImeDecodedPage? = null
        return submit(raw, prefixOnly = single, primary = false, offset = offset, onPage = { page = it })
            .thenApply { checkNotNull(page) }
    }
    override fun wholeChoices(raw: String, rows: List<String>) = menu?.takeIf { it.raw == raw }?.whole.orEmpty()
    @Volatile private var menu: Menu? = null
    // Committed-context cache maintained by the session from snapshots it already
    // verified. Used to re-order a page; the native prediction table is fetched once
    // per committed context, not once per keystroke.
    //
    // Key and table travel as one immutable value: two independent volatile fields
    // would let a reader observe a new context with the previous table and silently
    // reorder a page against the wrong sentence.
    private data class ContextRank(val context: String, val table: Map<String, Int>)
    @Volatile private var committedContext: String = ""
    @Volatile private var contextRank: ContextRank? = null
    override fun updateContext(context: String) {
        if (context == committedContext) return
        committedContext = context
        if (context.isEmpty()) contextRank = null
    }
    override fun rankContext(context: String, rows: List<String>): List<String> {
        if (!fullPinyinRecall || rows.size < 3) return rows
        // The explicit argument wins; the cached tail is the fallback so a caller that
        // only primed the decoder still gets contextual ordering.
        val effective = context.ifEmpty { committedContext }
        if (effective.isEmpty()) return rows
        val table = contextRank?.takeIf { it.context == effective }?.table ?: RimeTaskQueue.run {
            // The prediction table is a Rime request: it belongs on the Rime lane. Re-check
            // inside the lane so a serialized second caller cannot fetch the same context twice.
            contextRank?.takeIf { it.context == effective }?.table ?: ContextRank(effective,
                runCatching { RimePrediction.predictionTable(effective) }.getOrDefault(emptyMap()))
                .also { contextRank = it }.table
        }
        return RimePrediction.promote(rows, table)
    }
    override fun partialChoices(raw: String): Map<String, String> =
        menu?.takeIf { it.raw == raw.lowercase() }?.partial.orEmpty()
    override fun formattedSpelling(draft: String): String? {
        val prefix = draft.take(ImeChineseCandidateOrder.prefixEnd(draft))
        val suffix = draft.drop(prefix.length)
        return menu?.takeIf { it.raw == suffix.lowercase() }?.let { prefix + it.preedit }
    }
    // Signal at key admission, not after the actor finishes planning the new
    // spelling. Never run future continuations on the keyboard thread.
    private val spellingEpoch = java.util.concurrent.atomic.AtomicLong()
    override fun supersedeSpelling() { spellingEpoch.incrementAndGet() }
    private data class Job(val epoch: Long, val raw: String, val prefixOnly: Boolean, val glide: Boolean,
                           val future: CompletableFuture<List<String>>, val primary: Boolean, val retry: Boolean = false, val correction: Boolean = false,
                           val offset: Int = 0, val onPage: ((ImeDecodedPage) -> Unit)? = null)
    private val pending = AtomicReference<Job?>(null)
    private val running = AtomicBoolean(false)
    private val closed = AtomicBoolean(false)
    private val outstanding = ConcurrentHashMap.newKeySet<CompletableFuture<List<String>>>()
    private fun trackedResult(): CompletableFuture<List<String>> = CompletableFuture<List<String>>().also { result ->
        outstanding.add(result)
        result.whenComplete { _, _ -> outstanding.remove(result) }
        // A registration racing with close's drain completes itself.
        if (closed.get()) result.complete(emptyList())
    }
    private var session = ""
    private var sessionGeneration = -1L
    private var supportsSetSpelling = true
    private val isWubi = scheme == "wubi86" || scheme == "wubi98"
    private val wubiIndex by lazy { ImeChineseIndex(scheme) { app.assets.open(it) } }
    private val contextRefreshPending = AtomicBoolean(false)
    @Volatile private var contextRefreshAfter = 0L
    @Volatile private var contextWords = emptyMap<String,List<String>>()
    private fun contextCompletions(): List<String> {
        val sources = listOf("contacts", "calendar").filter { ImeContextSources.allowed(app, it) }
        if (sources.isEmpty()) {
            contextWords = emptyMap()
            contextRefreshAfter = 0L
            return emptyList()
        }
        val now = android.os.SystemClock.elapsedRealtime()
        if (now >= contextRefreshAfter && contextRefreshPending.compareAndSet(false,true)) {
            contextWorker.execute {
                try { if (!closed.get()) contextWords = sources.associateWith { ImeContextSources.read(app,it) } }
                finally { contextRefreshAfter = android.os.SystemClock.elapsedRealtime() + 10_000L; contextRefreshPending.set(false) }
            }
        }
        return sources.flatMap { contextWords[it].orEmpty() }
    }
    internal companion object {
        // First-screen budget: each verified row costs a set_spelling + select_absolute
        // JNI pair, so a keystroke must only pay for the visible strip. The rest of the
        // menu is paged by native offset (see nextOffset/decodePage) when the candidate
        // strip reaches its end or the expanded panel opens. Keep the session-side
        // publish wire limit in sync with FIRST_SCREEN_CANDIDATES.
        const val FIRST_SCREEN_CANDIDATES = 12
        const val PAGE_CANDIDATES = 32
        const val PREFIX_FIRST_SCREEN_CANDIDATES = 16
        val contextWorker = java.util.concurrent.Executors.newSingleThreadExecutor { task ->
            Thread(task,"OpenLessImeContext").apply { isDaemon = true }
        }
    }
    @Volatile private var hints: Map<String, String> = emptyMap()
    fun label(raw: String, text: String): String = if (isWubi) hints["$raw\u0000$text"]?.let { "$text $it" } ?: text else text
    override fun decode(raw: String): CompletableFuture<List<String>> = submit(raw, prefixOnly = false)
    override fun decodeCorrection(raw: String) = submit(raw, prefixOnly = false, primary = false, correction = true)
    override fun decodeVariant(raw: String) = submit(raw, prefixOnly = false, primary = false)
    override fun decodePrefix(raw: String): CompletableFuture<List<String>> = submit(raw, prefixOnly = true)
    override fun decodeGlide(raw: String): CompletableFuture<List<String>> = submit(raw, prefixOnly = false, glide = true)
    // Exact-code words from the bundled local nine-key index. Built lazily on
    // first use (worker thread); empty when the assets/dictionary are absent.
    private val localT9WordsIndex: ImeChineseIndex? by lazy(LazyThreadSafetyMode.NONE) {
        runCatching { ImeChineseIndex("pinyin9") { name -> app.assets.open(name) } }.getOrNull()
    }
    // Both candidate workers share the lazy, bounded shard cache.
    private val idiomLexicon: IdiomLexicon.Lexicon by lazy {
        IdiomLexicon.Lexicon(openShard = { c -> runCatching { app.assets.open("lexicon/idiom/shards/$c.tsv") }.getOrNull() })
    }
    // Shared by the native candidate actor and the legacy decoder worker.
    private val medicalLexicon: MedicalLexicon.Lexicon by lazy {
        MedicalLexicon.Lexicon(openShard = { c -> runCatching { app.assets.open("lexicon/medical/shards/$c.tsv") }.getOrNull() })
    }
    override fun localT9Words(digits: String): List<String> =
        if (!pinyin || isWubi || digits.isEmpty() || digits.any { it !in '0'..'9' }) emptyList()
        else localT9WordsIndex?.decode(digits)?.words.orEmpty()

    private fun submit(raw: String, prefixOnly: Boolean, glide: Boolean = false,
                       primary: Boolean = fullPinyinRecall && !prefixOnly && !glide, correction: Boolean = false,
                       offset: Int = 0, onPage: ((ImeDecodedPage) -> Unit)? = null): CompletableFuture<List<String>> {
        val result = trackedResult()
        if (isWubi && !Regex("[a-z]{1,4}").matches(raw)) { result.complete(emptyList()); return result }
        if (!pinyin || closed.get() || !Regex("[a-z'][a-z']{0,127}[，。！？；：、,.!?;:]?").matches(raw)) { result.complete(emptyList()); return result }
        val job = Job(spellingEpoch.get(), raw, prefixOnly, glide, result, primary, correction = correction, offset = offset, onPage = onPage)
        pending.getAndSet(job)?.future?.complete(emptyList())
        if (closed.get()) {
            pending.compareAndSet(job, null)
            result.complete(emptyList())
        } else schedule()
        return result
    }
    private val associations by lazy { StrokeUserFrequency.associations(app) }
    override fun recordPair(previous: String, word: String) {
        if (OpenLessAndroidPreferences.strokeAssociationEnabled(app)) associations.record(previous, word)
    }
    override fun personalNext(before: String) = if (OpenLessAndroidPreferences.strokeAssociationEnabled(app))
        RimePrediction.history(before) { associations.picksFor(it) } else emptyList()

    override fun predict(before: String): CompletableFuture<List<String>> {
        val result = trackedResult()
        if(closed.get()||before.isEmpty()){result.complete(emptyList());return result}
        try { executor.execute {
            if(closed.get()){result.complete(emptyList());return@execute}
            try {
                val layers = ImeModelLayers.read(app.imeOptions())
                if (layers.l2 || layers.l3) initialize(app)
                result.complete(layers.predict(RimePrediction.append("", before)) { prefix ->
                    val key = RimePrediction.lookupKey(prefix, OpenLessNative::nativeImeActorLiveCall)
                    val values = request("predict", "", key).optJSONArray("candidates")
                    RimePrediction.nativeRows(values)
                })
            } catch(_:Exception){result.complete(emptyList())}
        } } catch (_: RejectedExecutionException) { result.complete(emptyList()) }
        return result
    }
    private fun schedule() {
        if (!running.compareAndSet(false, true)) return
        try { executor.execute {
            try {
                while (!closed.get()) {
                    val job = pending.getAndSet(null) ?: break
                    try {
                        fun superseded() = job.epoch != spellingEpoch.get() || closed.get() || pending.get() != null
                        if (superseded()) continue
                        // Tool editors use the packaged Wubi table directly. The
                        // pinyin bridge has no Wubi session or candidate handles.
                        if (isWubi) {
                            val words = wubiIndex.decode(job.raw).words
                            if (superseded()) continue
                            val offset = job.offset.coerceIn(0, words.size)
                            // Tool drafts publish one bounded segment list and have no page loader.
                            val count = when {
                                job.onPage != null -> PAGE_CANDIDATES
                                toolEditor -> ImeChineseIndex.LIMIT
                                else -> FIRST_SCREEN_CANDIDATES
                            }
                            val page = words.drop(offset).take(count)
                            val next = (offset + page.size).takeIf { it < words.size }
                            if (job.onPage == null && !job.prefixOnly && !job.correction && !job.glide) {
                                menu = Menu(job.raw, job.raw, emptyMap(), words.toSet(), next)
                                hints = words.associate { "${job.raw}\u0000$it" to "〔${job.raw}〕" }
                            }
                            job.onPage?.invoke(ImeDecodedPage(page, emptyMap(), next))
                            job.future.complete(page)
                            continue
                        }
                        // Maintenance invalidates native sessions by bumping generation.
                        // Avoid re-entering synchronized init/preferences on every probe.
                        if (sessionGeneration != generation()) session = ""
                        if (session.isEmpty()) initialize(app)
                        val currentGeneration = generation()
                        if (sessionGeneration != currentGeneration) session = ""
                        if (session.isEmpty()) {
                            // The actor expands double-pinyin and T9 to canonical full pinyin.
                            // Never send those expanded queries to a double-pinyin schema again.
                            val schemaArg = if (fullPinyinRecall) "android_full" else ""
                            session = request("create_exact", "", schemaArg).getString("session")
                            sessionGeneration = currentGeneration
                            supportsSetSpelling = true
                            check(session.isNotEmpty() && generation() == currentGeneration)
                        }
                        val rawInput = job.raw.takeWhile { it in 'a'..'z' || it=='\'' }; val suffix = job.raw.substring(rawInput.length)
                        // Leading i/u/v have no standard full-pinyin syllable: repair the
                        // private query spelling locally so they never publish an empty menu.
                        val input = if (fullPinyinRecall && !isWubi) ImePinyinFallback.rewriteSpelling(rawInput) else rawInput
                        val aliased = input != rawInput
                        fun resetSpelling(): org.json.JSONObject? {
                            if (superseded()) return null
                            if (supportsSetSpelling && !isWubi) {
                                val state = runCatching { request("set_spelling", session, input) }.getOrNull()
                                if (state?.has("revision") == true) return state
                                supportsSetSpelling = false // compatibility with older packaged Rime bridges
                            }
                            var state = request("clear", session, "")
                            for (c in input) {
                                if (superseded()) return null
                                state = request("key", session, c.code.toString())
                                if (state.optString("commit").isNotEmpty()) return null
                            }
                            return state
                        }
                        val state = resetSpelling()?.takeUnless { superseded() }?.let { spelling ->
                            val range = if (job.offset == 0) "" else "${job.offset}@${spelling.getLong("revision")}"
                            request("candidates", session, range).also { page ->
                                if (job.offset != 0) {
                                    check(page.getInt("candidateOffset") == job.offset)
                                    check(page.getLong("revision") == spelling.getLong("revision"))
                                }
                            }
                        }
                        val rows = state?.getJSONArray("candidates")
                        val valid = mutableListOf<String>()
                        val partial = linkedMapOf<String, String>()
                        val whole = mutableSetOf<String>()
                        // Each selection reconstructs the entire spelling, so every verified
                        // row costs a set_spelling + select_absolute JNI pair. The first
                        // screen only verifies the visible strip; the remaining native menu
                        // is paged by absolute index (Menu.next / decodePage) when the user
                        // reaches the end of the strip or opens the expanded panel. Never
                        // truncate: `examined` is the native cursor into the menu, so paging
                        // resumes exactly after the last examined row, singles included.
                        val longFull = fullPinyinRecall && input.length >= 6 && suffix.isEmpty()
                        val limit = when {
                            job.correction -> 1
                            job.glide -> 12
                            job.onPage != null -> PAGE_CANDIDATES
                            longFull && job.primary -> 8
                            longFull && !job.prefixOnly -> 4
                            job.primary -> FIRST_SCREEN_CANDIDATES
                            else -> FIRST_SCREEN_CANDIDATES
                        }
                        // Single-character (prefix) probes scan past multi-character rows
                        // without selecting them; cap collected singles so the first frame
                        // stays bounded while the native cursor still advances row by row.
                        val validLimit = when {
                            job.onPage != null -> PAGE_CANDIDATES
                            job.prefixOnly -> PREFIX_FIRST_SCREEN_CANDIDATES
                            else -> Int.MAX_VALUE
                        }
                        val singleLetter = fullPinyinRecall && job.raw.length == 1 && job.raw[0] in 'a'..'z' &&
                            (job.primary || job.onPage != null)
                        // Skip phrase completions without spending a selection round trip.
                        val scanBound = rows?.length() ?: 0
                        var examined = 0
                        var selections = 0
                        if (rows != null) for (index in 0 until scanBound) {
                            if (valid.size >= validLimit || selections >= limit || (!singleLetter && index >= limit)) break
                            if (superseded()) break
                            val label = rows.getString(index)
                            if ((job.prefixOnly || singleLetter) && ImeChineseCandidateOrder.hanCount(label) != 1) { examined++; continue }
                            selections++
                            // The exact, non-learning schema has deterministic order for identical
                            // input. No need to enumerate the whole menu again for each selection.
                            // Count this row only once its verdict is committed to a
                            // result list; a failed reset/selection breaks the scan
                            // and paging must resume AT this row, never past it.
                            val fresh = if (index == 0) state else resetSpelling() ?: break
                            examined++
                            val revision = if (fresh.has("revision")) fresh.getLong("revision")
                                else request("state", session, "").optLong("revision", state.getLong("revision"))
                            if (superseded()) break
                            var chosen = request("select_absolute", session, "${job.offset + index}@$revision")
                            // A segmented Rime choice may select only the first syllable.
                            // Finish it inside this private, non-learning session so the actor
                            // receives a whole-query sentence, never a partial consume claim.
                            val segmented = chosen.optString("commit").isEmpty() && chosen.optString("input").isNotEmpty()
                            // Never fabricate a correction by confirming an unrelated partial tail.
                            if (segmented && job.correction) { examined--; break }
                            if (segmented && !job.prefixOnly) {
                                // Preserve the native segment BEFORE private confirmation.
                                // Never infer consumed spelling from a Han character count.
                                if (!aliased && (job.primary || job.onPage != null) && (suffix.isEmpty() || suffix == ".") && ImeChineseCandidateOrder.isChineseCandidate(label)) {
                                    val display = ImePinyinDisplay.from(input, chosen.optString("preedit"))
                                    if (display.text.take(ImeChineseCandidateOrder.prefixEnd(display.text)) == label) {
                                        val tail = input.drop(display.hit(label.length))
                                        if (tail.isNotEmpty() && label !in whole) partial.putIfAbsent(label, tail + suffix)
                                    }
                                }
                                if (superseded()) break
                                chosen = request("confirm", session, "")
                            }
                            val committed = chosen.optString("commit")
                            // A confirm can echo an undecodable tail. Only all-Han
                            // confirmations are whole Chinese candidates for full pinyin.
                            if (committed.isNotEmpty() && chosen.optString("input").isEmpty() &&
                                (!fullPinyinRecall || !segmented || ImeChineseCandidateOrder.isChineseCandidate(committed))) {
                                valid.add(committed + suffix)
                                // A later page must resolve duplicate whole/partial labels just like the first page.
                                if ((job.primary || job.onPage != null) && !segmented) {
                                    whole.add(committed + suffix)
                                    partial.remove(committed + suffix)
                                }
                                if (job.glide && valid.count { it.any(::isPinyinHan) } == 3) break
                            }
                        }
                        if (superseded()) continue
                        // Exact-code idioms and medical terms (full pinyin or >=4-letter
                        // 简拼), looked up from this Rime lane only. The >=4-letter gate
                        // keeps short codes untouched; the trailing suffix is re-attached
                        // so punctuation passes through unchanged.
                        // Primary full-pinyin queries only: glide, prefix probes, correction
                        // /variant lanes, paging and offset pages never touch either table.
                        val lexiconLane = fullPinyinRecall && !isWubi && job.primary && !job.glide && !job.prefixOnly && !job.correction && job.offset == 0
                        val lexiconLetters = rawInput.replace("'", "")
                        val lexiconEligible = lexiconLane && lexiconLetters.length >= IdiomLexicon.MIN_CODE_LETTERS && lexiconLetters.all { it in 'a'..'z' }
                        val idiomHits: List<IdiomLexicon.Entry> = if (lexiconEligible) idiomLexicon.lookup(rawInput) else emptyList()
                        val medicalHits: List<IdiomLexicon.Entry> = if (lexiconEligible) medicalLexicon.lookup(rawInput) else emptyList()
                        val merged = if (job.onPage != null || job.prefixOnly || job.glide || job.correction) valid else {
                            val local0 = if (fullPinyinRecall && allowSavedPhrases) ImeLocalTerms.merge(app.imeOptions(), job.raw, valid) else valid
                            // Combined placement (see MedicalLexicon.mergeCombined): a
                            // leading unique/full-pinyin medical hit takes the first seat;
                            // duplicate same-code idiom 简拼 never displaces the ordinary
                            // head. Ordinary rows are inserted around, never truncated.
                            val local = if (idiomHits.isEmpty() && medicalHits.isEmpty()) local0
                                else MedicalLexicon.mergeCombined(job.raw, medicalHits, idiomHits, local0, suffix)
                            // Gap 1 (decoder side): a word the decoder only reached
                            // as a segmented partial keeps its partial entry and
                            // segmentRows continuation. It must not be marked
                            // whole merely because merge() promoted the same text
                            // as a pack word; whole.addAll would strip it from
                            // partial and click-time authorizeTail would reject it.
                            if (local !== valid) whole.addAll((local - valid.toSet()).filterNot { it in partial })
                            ImeContactNames.complete(job.raw, local, (ImeContactNames.names(app) + contextCompletions()).distinct())
                        }
                        val rankedMerged = if (fullPinyinRecall && (job.primary || job.onPage != null))
                            ImePinyinSpace.rankSpelling(job.raw, merged) else merged
                        // rankSpelling's character budget may demote a long medical word
                        // for abbreviated codes (no syllable parse); the lexicon's
                        // explicit leading seat must survive that display ranking.
                        val medicalLeader = if (!lexiconEligible || medicalHits.isEmpty() || !MedicalLexicon.leads(job.raw, medicalHits)) null else {
                            val clean = rawInput.replace("'", "")
                            val leadingWords = (medicalHits.filter { it.fullPinyin == clean } + medicalHits.filter { it.fullPinyin != clean })
                                .map { it.word + suffix }.distinct()
                            // Only a full-pinyin medical lead outranks an idiom full-pinyin
                            // lead for the same typed code; otherwise the idiom lead stays.
                            val idiomLead = idiomHits.any { it.fullPinyin == clean } || (leadingWords.isNotEmpty() && rankedMerged.firstOrNull() in idiomHits.map { it.word + suffix }.toSet())
                            if (idiomLead && medicalHits.none { it.fullPinyin == clean }) null
                            else leadingWords.firstOrNull { it in rankedMerged }
                        }
                        val result = if (medicalLeader == null) rankedMerged
                            else listOf(medicalLeader) + rankedMerged.filter { it != medicalLeader }
                        if (superseded()) continue
                        check(generation() == currentGeneration)
                        val next = if (rows != null && examined > 0 &&
                            (examined < rows.length() || state.optBoolean("candidateHasNext"))) job.offset + examined else null
                        if (state != null) job.onPage?.invoke(ImeDecodedPage(result, partial, next))
                        if (job.primary) {
                            menu = Menu(job.raw, state?.optString("preedit").orEmpty().ifEmpty { rawInput } + suffix, if (aliased) emptyMap() else partial, whole, next)
                        }
                        val finalResult = if (result.isEmpty() && fullPinyinRecall && !isWubi && !job.correction && !job.glide) {
                            val fallback = ImePinyinFallback.fallbackCandidates(job.raw)
                            if (fallback.isEmpty()) result else {
                                if (job.primary) menu = Menu(job.raw, rawInput + suffix, emptyMap(), fallback.toSet(), null)
                                fallback
                            }
                        } else result
                        job.future.complete(finalResult)
                    } catch (error: Exception) {
                        android.util.Log.e("OpenLessIme", "Private Rime decode failed (${error.javaClass.simpleName})")
                        destroySession()
                        // Retry only private reads, never a host write. CAS gives a newer key priority.
                        if (!job.retry && !closed.get()) {
                            val retry = job.copy(retry = true)
                            if (pending.compareAndSet(null, retry) && closed.get()) pending.compareAndSet(retry, null)
                        }
                    } finally {
                        // Only a queued retry may keep this future outstanding.
                        if (pending.get()?.future !== job.future) job.future.complete(emptyList())
                    }
                }
            } finally {
                running.set(false)
                if (pending.get() != null && !closed.get()) schedule()
                if (closed.get()) destroySession()
            }
        } } catch (_: RejectedExecutionException) {
            val rejected = pending.getAndSet(null)
            running.set(false)
            rejected?.future?.complete(emptyList())
            if (pending.get() != null && !closed.get()) schedule()
        }
    }
    private fun destroySession() {
        if (session.isNotEmpty()) runCatching { if (sessionGeneration == generation()) request("destroy", session, "") }
        session = ""
    }
    fun close() {
        if (!closed.compareAndSet(false, true)) return
        pending.getAndSet(null)?.future?.complete(emptyList())
        outstanding.forEach { it.complete(emptyList()) }
        // Always queue cleanup on the Rime lane; a decode may be unwinding.
        try { executor.execute { destroySession() } } catch (_: RejectedExecutionException) { }
    }
}
