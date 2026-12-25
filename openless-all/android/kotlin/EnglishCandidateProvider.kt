package com.openless.app

import android.content.Context
import android.os.Handler
import android.os.Looper

/**
 * English word suggestions backed by the bundled frequency lexicon
 * (assets/english-frequency.tsv: word<TAB>frequency, descending; loaded once
 * lazily on the query executor) plus a separate GPL-3.0 melt supplement
 * (assets/english-melt-supplement.tsv: text<TAB>code, both verbatim from
 * rime-ice's melt_en / melt_en_ext; see
 * scripts/build-english-melt-supplement.py) and local user words. The
 * supplement is a distinct asset/license from the CC BY-SA 4.0 frequency
 * file and is never merged into it at build time; rows are unified only
 * in memory here.
 *
 * Verbatim storage: this provider returns the stored text exactly as
 * bundled (base pair (w, w); supplement pair the source (text, code) --
 * both halves verbatim, original case/spaces/punctuation kept), so
 * proper forms such as AutoCAD and space-inserted forms such as
 * "New York" (code NewYork) are not case-mangled here. Submission is
 * NOT always as stored: EnglishAutoText.candidateText applies the real
 * submission contract when a candidate is committed -- caps lock or a
 * typed prefix of length > 1 that is all-uppercase uppercases the word,
 * a typed prefix whose first character is uppercase titlecases the
 * word's first character only (rest unchanged), and otherwise the word
 * is submitted verbatim. Matching is case-insensitive, ordered
 * deterministically as: base-frequency tier before supplement tier,
 * then exact-case code prefix before case-folded-only code prefix, then
 * bundled file order (the stable user-frequency score sorts above all
 * of these; the first three of that order are then fixed, and only in
 * the remainder may a fully folded-coded candidate move ahead).
 * Same code
 * with several texts keeps every text. Entries
 * with an empty text/code or a control character are rejected on load
 * and never emitted. Loading deduplicates only exact (code, text)
 * pairs, so a supplement entry whose lowercase form coincides with a
 * base word (Aaron/AI next to aaron/ai) is a distinct bundled entry.
 * Bundled words, base and supplement alike, are never recorded as
 * removable custom words (membership is by lowercase text in
 * [lexiconSet], covering every bundled case form).
 *
 * Previously backed by Rime's melt_eng schema via OpenLessRime (JNI session
 * "english"). The frequency asset was already packaged in the APK but unused
 * by any code path (verified: no other reference to it in source). This
 * replaces that one call site with the native lexicon; it does not disable
 * English suggestions and does not fall back to Rime on any path.
 */
internal class EnglishCandidateProvider(context: Context) {
    private val appContext = context.applicationContext
    private val userFrequency = EnglishUserFrequency(context)
    private val executor = LatestCandidateQuery()
    private val main = Handler(Looper.getMainLooper())

    private var loaded = false
    /** Words the user typed that are not in the bundled lexicon (prefix-matched locally). */
    private val customWords = HashSet<String>()
    private val excludedWords = HashSet<String>()

    /**
     * Bundled lexicon entries in file order; list index is the rank
     * tie-break. Base entries use their lowercase word as both code and
     * text. Supplement entries keep the source text and code verbatim
     * (original case in both), so exact-case code matches can be ranked
     * above case-folded-only matches; the text is returned to the caller
     * verbatim and candidateText applies its contract at submission.
     */
    private data class LexiconEntry(val code: String, val text: String)

    /** Pre-folded bucket row: avoids re-folding or full-lexicon scans per query. */
    private data class BucketEntry(
        val entry: LexiconEntry,
        val foldedCode: String,
        val foldedText: String,
        val baseTier: Int,
        val index: Int,
    )

    @Volatile private var lexicon: List<LexiconEntry> = emptyList()
    @Volatile private var lexiconBuckets: Map<Char, List<BucketEntry>> = emptyMap()
    /** Count of leading base-frequency rows in [lexicon]; the rest are supplement tier. */
    @Volatile private var baseRowCount: Int = 0
    /** Lowercase text forms of every bundled entry (base + supplement). */
    @Volatile private var lexiconSet: Set<String> = emptySet()

    /**
     * Deterministic match ordering (requirement 6), applied identically
     * on every query. For a typed prefix exactly as typed (trimmed only):
     * tier 0 = an exact-case code prefix match (`code.startsWith(typed)`);
     * tier 1 = a case-insensitive-only code prefix match
     * (`code.lowercase().startsWith(typed.lowercase())`). Base-frequency
     * rows sort before supplement rows within each tier, then bundled
     * file order. A stable user-frequency score sort sits above this
     * ordering. Returned texts are verbatim and are deduplicated only by
     * exact text (first ranked occurrence wins) so one code keeps all
     * of its distinct texts. Only after that original order is fixed are
     * its first three entries held in place and, in the remainder, texts
     * having any code whose folded form equals the folded input move
     * ahead (stable within each group).
     */
    private data class RankedEntry(
        val text: String,
        val baseTier: Int,
        val caseTier: Int,
        val index: Int,
        val fullyCoded: Boolean = false,
    )

    fun queryTopN(prefix: String, limit: Int = 3, callback: (List<String>) -> Unit) {
        val typed = prefix.trim()
        val normalized = typed.lowercase()
        if (normalized.isEmpty() || normalized.any { it.isISOControl() }) {
            cancelPendingQuery()
            callback(emptyList())
            return
        }
        executor.lookup {
            val result = runCatching {
                ensureLoaded()
                // Match by code, not text: supplement codes include alias
                // codes (e.g. "Sep" -> "September") and spaceless codes
                // ("NewYork" -> "New York") whose text may not start with
                // the typed prefix. Base codes equal their lowercase texts.
                // Custom words lead (preserving the prior custom-first
                // merge), then bundled rows in [RankedEntry] order.
                val customMatches = customWords
                    .filter { it.startsWith(normalized) && it !in excludedWords }
                val bucket = lexiconBuckets[normalized.first()].orEmpty()
                val ranked = bucket.mapNotNull { row ->
                    if (!row.foldedCode.startsWith(normalized)) return@mapNotNull null
                    if (row.foldedText in excludedWords) return@mapNotNull null
                    RankedEntry(
                        text = row.entry.text,
                        baseTier = row.baseTier,
                        caseTier = if (row.entry.code.startsWith(typed)) 0 else 1,
                        index = row.index,
                        fullyCoded = normalized.length >= 2 && row.foldedCode == normalized,
                    )
                }.sortedWith(compareBy({ it.baseTier }, { it.caseTier }, { it.index }))
                val orderedTexts = (customMatches + ranked.map { it.text }).distinct()
                // Score is computed exactly once per distinct text; the
                // descending sort below is the original order.
                val scores = orderedTexts.associateWith { userFrequency.score(it) }
                val byScore = orderedTexts.sortedByDescending { scores[it] ?: 0.0 }
                // A text may carry several codes (one per lexicon row);
                // it is a full folded-code match if ANY of its codes folds
                // to the whole normalized input (length >= 2). The flag is
                // per text, so multi-code texts cannot be missed by looking
                // only at the row that won deduplication.
                val fullyCoded = ranked.filter { it.fullyCoded }.map { it.text }.toSet()
                // Hold the original first three in place; only the
                // remainder is stably partitioned (full matches first).
                val head = byScore.take(3)
                val tail = byScore.drop(3)
                (head + tail.filter { it in fullyCoded } + tail.filterNot { it in fullyCoded })
                    .take(limit)
            }.getOrElse { failure ->
                android.util.Log.w(
                    "OpenLessEnglish",
                    "english query failed: ${failure.javaClass.simpleName}",
                )
                emptyList()
            }
            main.post { callback(result) }
        }
    }

    fun isCustomWord(word: String): Boolean = userFrequency.hasCustomWord(word)

    /** Removes a learned custom word and hides it from future suggestions. */
    fun forgetCustomWord(word: String) {
        val normalized = word.trim().lowercase()
        if (normalized.isEmpty()) return
        executor.execute {
            userFrequency.removeCustomWord(normalized)
            customWords.remove(normalized)
            excludedWords.add(normalized)
        }
    }

    fun recordCommit(word: String) {
        val normalized = word.trim().lowercase()
        if (normalized.length < 2) return
        executor.execute {
            ensureLoaded()
            userFrequency.record(normalized)
            if (normalized !in customWords && normalized !in lexiconSet) {
                userFrequency.addCustomWord(normalized)
                customWords.add(normalized)
            }
        }
    }

    fun cancelPendingQuery() = executor.cancelPending()

    fun shutdown() {
        cancelPendingQuery()
        executor.shutdown()
    }

    private companion object {
        const val FREQUENCY_ASSET = "english-frequency.tsv"
        const val SUPPLEMENT_ASSET = "english-melt-supplement.tsv"
    }

    private fun String.isValidEntry(): Boolean =
        isNotEmpty() && none { it.isISOControl() }

    private fun ensureLoaded() {
        if (loaded) return
        synchronized(this) {
            if (loaded) return
            runCatching { customWords.addAll(userFrequency.customWords()) }
            // Same lazy single-load discipline as other lexicons in this
            // codebase: read on the query executor, never on the UI thread.
            // A missing/corrupt asset degrades to custom-words-only, exactly
            // as a failed Rime query previously degraded to custom-only
            // (the getOrElse above); it never re-enters any Rime path.
            val baseRows = runCatching {
                appContext.assets.open(FREQUENCY_ASSET).bufferedReader().useLines { lines ->
                    lines.map { it.substringBefore('\t').trim() }
                        .filter { it.isValidEntry() }
                        .distinct()
                        .map { LexiconEntry(code = it, text = it) }
                        .toList()
                }
            }.getOrDefault(emptyList())
            // Separate GPL-3.0 supplement (see class doc). A missing/corrupt
            // supplement degrades to the frequency lexicon alone. Text and
            // code are kept verbatim (original case, spaces, punctuation);
            // empty/control-char entries are rejected. No code- or
            // text-uniqueness dedup: one code keeps all of its texts, and
            // a (code, text) pair already carried verbatim by the base
            // frequency self-code is the only duplicate dropped.
            val supplementRows = runCatching {
                appContext.assets.open(SUPPLEMENT_ASSET).bufferedReader().useLines { lines ->
                    lines.filter { !it.startsWith("#") }
                        .map { line ->
                            LexiconEntry(
                                code = line.substringAfter('\t', "").trim(),
                                text = line.substringBefore('\t').trim(),
                            )
                        }
                        .filter { it.text.isValidEntry() && it.code.isValidEntry() }
                        .toList()
                }
            }.getOrDefault(emptyList())
            val seenTexts = HashSet<String>()
            val seenPairs = HashSet<Pair<String, String>>()
            val merged = ArrayList<LexiconEntry>(baseRows.size + supplementRows.size)
            for (entry in baseRows) {
                seenTexts.add(entry.text.lowercase())
                if (seenPairs.add(entry.code to entry.text)) merged += entry
            }
            baseRowCount = merged.size
            for (entry in supplementRows) {
                seenTexts.add(entry.text.lowercase())
                if (seenPairs.add(entry.code to entry.text)) merged += entry
            }
            lexicon = merged
            lexiconBuckets = merged.mapIndexedNotNull { index, entry ->
                val foldedCode = entry.code.lowercase()
                foldedCode.firstOrNull()?.let { first ->
                    first to BucketEntry(
                        entry = entry,
                        foldedCode = foldedCode,
                        foldedText = entry.text.lowercase(),
                        baseTier = if (index < baseRowCount) 0 else 1,
                        index = index,
                    )
                }
            }.groupBy({ it.first }, { it.second })
            lexiconSet = seenTexts
            loaded = true
        }
    }
}
